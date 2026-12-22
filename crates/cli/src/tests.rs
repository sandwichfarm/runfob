//! End-to-end prompt scripts. No GitHub call or physical device handle is used.
use crate::{
    args::{Args, tools, workers},
    artifacts::{Destination, bundles, publish, size},
    backend::{Backend, System},
    dispatch,
    ui::{Kind, Ui, clean},
};
use anyhow::{Result, bail, ensure};
use clap::{CommandFactory, Parser};
use runfob_core::{Credential, Delivery, Profile, Scope, Secret};
use runfob_devices::Device;
use runfob_media::Image;
use runfob_release::{Release, fixtures};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub(crate) const EXAMPLE: &[u8] = &[7; 4096];
const JOB: &str = "dummy-job-value";
const ASSETS: &str = "dummy-release-value";
const PASSPHRASE: &str = "sample-unlock-value";
const TEST_KEY: &str = "-----BEGIN PRIVATE KEY-----\nfixture-only\n-----END PRIVATE KEY-----\n";

pub(crate) fn device() -> Device {
    Device {
        id: "fixture".into(),
        model: "Test drive".into(),
        serial: "TEST8C42".into(),
        bytes: 32_000_000_000,
        volumes: vec!["FIELD".into()],
    }
}

#[derive(Default)]
struct Fixture {
    events: Vec<String>,
    drives: Vec<Device>,
    scan_fails: bool,
    auth_fails: bool,
    no_groups: bool,
    failed_file: bool,
    transfer_fails: bool,
    write_fails: bool,
    profile: Option<Profile>,
}

impl Backend for Fixture {
    fn devices(&mut self) -> Result<Vec<Device>> {
        self.events.push("scan".into());
        ensure!(!self.scan_fails, "scan failed");
        Ok(self.drives.clone())
    }
    fn installation(&mut self, _: &Scope, client: &str, key: &Secret) -> Result<u64> {
        assert_eq!(client, "sample.client");
        assert_eq!(key.expose(), TEST_KEY);
        self.events.push("find app".into());
        Ok(88)
    }
    fn groups(&mut self, org: &str, _: &Credential) -> Result<Vec<runfob_github::Group>> {
        assert_eq!(org, "orchard");
        self.events.push("groups".into());
        Ok(if self.no_groups {
            vec![]
        } else {
            vec![runfob_github::Group {
                id: 55,
                name: "trusted builds".into(),
            }]
        })
    }
    fn check(&mut self, scope: &Scope, _: &Credential) -> Result<()> {
        self.events.push("access".into());
        scope.validate()?;
        ensure!(!self.auth_fails, "test access denied");
        Ok(())
    }
    fn release(&mut self, cache: Option<&Path>, token: Option<&Secret>) -> Result<Release> {
        if let Some(t) = token {
            assert_eq!(t.expose(), ASSETS);
        }
        self.events
            .push(if cache.is_some() { "local" } else { "manifest" }.into());
        Ok(fixtures::release(EXAMPLE))
    }
    fn download(
        &mut self,
        release: &Release,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        if let Some(t) = token {
            assert_eq!(t.expose(), ASSETS);
        }
        self.events.push(id.into());
        ensure!(!self.transfer_fails, "transfer interrupted");
        let data = if self.failed_file {
            &b"corrupt"[..]
        } else {
            EXAMPLE
        };
        fs::write(dir.join(&release.component(id)?.filename), data)?;
        progress(data.len() as u64);
        Ok(())
    }
    fn seal(&mut self, profile: &Profile, passphrase: &Secret) -> Result<Vec<u8>> {
        self.events.push("seal".into());
        profile.validate()?;
        assert_eq!(passphrase.expose(), PASSPHRASE);
        self.profile = Some(profile.clone());
        Ok(runfob_vault::fixtures::image())
    }
    fn write(
        &mut self,
        destination: &Destination,
        confirmation: &str,
        image: &Image<'_>,
        ui: &mut dyn Ui,
    ) -> Result<()> {
        self.events.push("write".into());
        ensure!(!self.write_fails, "read-back failed");
        match destination {
            Destination::Usb(d) => {
                assert_eq!(confirmation, d.confirmation());
                assert!(self.drives.contains(d));
                ui.progress("Checking files", 1, 1);
                ui.progress("Writing", 1, 1);
                ui.progress("Verifying", 1, 1);
                Ok(())
            }
            Destination::File(path) => {
                assert!(confirmation.is_empty());
                assert!(path.starts_with(std::env::temp_dir()));
                publish(path, image, ui, &std::sync::atomic::AtomicBool::new(false))
            }
        }
    }
}

pub(crate) struct Script<'a> {
    answers: VecDeque<&'a str>,
    pub(crate) transcript: String,
    interactions: usize,
    disconnect_after: Option<usize>,
}

impl<'a> Script<'a> {
    pub(crate) fn new(answers: &[&'a str]) -> Self {
        Self {
            answers: answers.iter().copied().collect(),
            transcript: String::new(),
            interactions: 0,
            disconnect_after: None,
        }
    }
    fn connected(&mut self) -> Result<()> {
        ensure!(
            self.disconnect_after != Some(self.interactions),
            "terminal disconnected"
        );
        self.interactions += 1;
        Ok(())
    }
    fn answer(&mut self) -> Result<&'a str> {
        self.connected()?;
        let Some(value) = self.answers.pop_front() else {
            bail!("no more input");
        };
        Ok(value)
    }
    fn record(&mut self, line: &str) {
        self.transcript.push_str(line);
        self.transcript.push('\n');
    }
    fn assert_redacted(&self) {
        for secret in [JOB, ASSETS, PASSPHRASE, TEST_KEY, "sample-wifi-value"] {
            assert!(!self.transcript.contains(secret));
        }
    }
}

impl Ui for Script<'_> {
    fn show(&mut self, _: Kind, msg: &str) -> Result<()> {
        self.connected()?;
        if let Some((_, rest)) = msg.split_once(" free for staging") {
            self.record(&format!("<host> · <free> free for staging{rest}"));
        } else {
            self.record(msg);
        }
        Ok(())
    }
    fn choose(&mut self, title: &str, entries: &[String], initial: usize) -> Result<usize> {
        let response = self.answer()?;
        let i = if response.is_empty() {
            initial
        } else {
            response.parse::<usize>()? - 1
        };
        self.record(&format!("{title} > {}", entries[i]));
        Ok(i)
    }
    fn multiple(&mut self, title: &str, items: &[String], initial: &[usize]) -> Result<Vec<usize>> {
        let raw = self.answer()?;
        let choices = if raw.is_empty() {
            initial.to_vec()
        } else {
            crate::ui::numbers(raw, items.len(), true).unwrap()
        };
        self.record(title);
        for (i, label) in items.iter().enumerate() {
            let mark = if choices.contains(&i) { "x" } else { " " };
            self.record(&format!("  [{mark}] {label}"));
        }
        Ok(choices)
    }
    fn input(&mut self, title: &str, default: &str) -> Result<String> {
        let value = self.answer()?;
        let answer = if value.is_empty() { default } else { value };
        self.record(&format!("{title} > {answer}"));
        Ok(answer.into())
    }
    fn secret(&mut self, title: &str) -> Result<Secret> {
        self.record(&format!("{title} > [hidden]"));
        Ok(Secret::new(self.answer()?))
    }
    fn progress(&mut self, phase: &str, done: u64, total: u64) {
        if done == total {
            self.record(&format!("{phase}  100%"));
        }
    }
}

fn args(arguments: &[&str]) -> Args {
    Args::parse_from(std::iter::once("runfob").chain(arguments.iter().copied()))
}

fn run(arguments: &[&str], fixture: &mut Fixture, script: &mut Script<'_>) -> Result<String> {
    let mut out = vec![];
    let result = dispatch(&args(arguments), true, fixture, script, &mut out);
    script.assert_redacted();
    result?;
    assert!(script.answers.is_empty());
    Ok(String::from_utf8(out)?)
}

pub(crate) fn stage_cache() -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let release = fixtures::release(EXAMPLE);
    release.save(dir.path())?;
    for c in &release.manifest.components {
        fs::write(dir.path().join(&c.filename), EXAMPLE)?;
    }
    Ok(dir)
}

const STANDARD: &[&str] = &[
    "",
    "orchard/api",
    "2",
    JOB,
    "",
    "",
    "",
    PASSPHRASE,
    PASSPHRASE,
];

#[test]
fn signed_setup_transcript() -> Result<()> {
    let mut backend = Fixture {
        drives: vec![device()],
        ..Default::default()
    };
    let mut ui = Script::new(&[STANDARD, &["3", "", "ERASE 8C42"]].concat());
    run(
        &["setup", "--tools", "node,rust,python", "--workers", "4"],
        &mut backend,
        &mut ui,
    )?;
    assert_eq!(
        backend.events,
        [
            "scan", "access", "manifest", "scan", "efi", "host", "worker", "node", "python",
            "rust", "seal", "write"
        ]
    );
    let p = backend.profile.unwrap();
    assert_eq!(p.settings.workers, 4);
    assert_eq!(p.tools, ["node", "python", "rust"]);
    assert!(p.download_token.is_none());
    let expected = include_str!("../tests/fixtures/setup.txt")
        .replace("{version-width-9}", &format!("{:<9}", runfob_core::VERSION))
        .replace("{version}", runfob_core::VERSION);
    let platform_independent = ui
        .transcript
        .lines()
        .filter(|s| !s.starts_with("Windows may request permission"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(platform_independent, expected.trim_end());
    Ok(())
}

#[test]
fn restricted_group_app_private_download_and_custom_defaults() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let key = dir.path().join("example.pem");
    fs::write(&key, TEST_KEY)?;
    let path = dir.path().join("disk.img");
    let mut ui = Script::new(&[
        "2",
        "orchard",
        "",
        "sample.client",
        key.to_str().unwrap(),
        "",
        ASSETS,
        "4",
        "",
        "2",
        "2",
        "Studio",
        "sample-wifi-value",
        "3",
        "3",
        "4",
        "lab, workshop",
        "5",
        "17",
        "5",
        "2",
        "6",
        "1,2,3,4",
        "",
        "short",
        PASSPHRASE,
        "wrong",
        PASSPHRASE,
        PASSPHRASE,
        "2",
        "",
        key.to_str().unwrap(),
        "",
        path.to_str().unwrap(),
        "",
    ]);
    let mut fixture = Fixture {
        scan_fails: true,
        ..Default::default()
    };
    run(
        &["--delivery", "download", "--private-release"],
        &mut fixture,
        &mut ui,
    )?;
    assert_eq!(
        fixture.events,
        [
            "scan", "find app", "groups", "access", "manifest", "scan", "scan", "scan", "efi",
            "host", "seal", "write"
        ]
    );
    let p = fixture.profile.unwrap();
    assert!(matches!(p.scope, Scope::Organization { group_id: 55, .. }));
    assert_eq!(p.settings.workers, 2);
    assert_eq!(p.keyboard, "hu");
    assert_eq!(p.tools, ["native"]);
    assert_eq!(p.labels, ["lab", "workshop"]);
    assert!(
        p.settings.keep_history
            && p.settings.reduce_motion
            && p.settings.compact
            && p.settings.sound
    );
    assert_eq!(p.download_token.unwrap().expose(), ASSETS);
    assert_eq!(p.wifi.unwrap().ssid, "Studio");
    assert!(path.is_file());
    Ok(())
}

#[test]
fn edits_clear_destination_and_recheck_new_credentials() -> Result<()> {
    let cache = stage_cache()?;
    let mut fixture = Fixture {
        drives: vec![device()],
        ..Default::default()
    };
    let mut ui = Script::new(
        &[
            STANDARD,
            &[
                "3",
                "2",
                "3",
                "3",
                "",
                "orchard/frontend",
                "2",
                "replacement",
                "3",
                "4",
                "none",
                "2",
                ASSETS,
                "3",
                "5",
                "3",
                "2",
                "2",
                "",
                "4",
                "none",
                "",
                PASSPHRASE,
                PASSPHRASE,
                "3",
                "6",
                PASSPHRASE,
                PASSPHRASE,
                "3",
                "",
                "ERASE 8C42",
            ],
        ]
        .concat(),
    );
    run(
        &[
            "--release-dir",
            cache.path().to_str().unwrap(),
            "--private-release",
        ],
        &mut fixture,
        &mut ui,
    )?;
    assert_eq!(fixture.events.iter().filter(|e| *e == "access").count(), 2);
    assert_eq!(fixture.events.iter().filter(|e| *e == "write").count(), 1);
    let p = fixture.profile.unwrap();
    assert_eq!(p.keyboard, "de");
    assert!(matches!(p.scope, Scope::Repository { repo, .. } if repo == "frontend"));
    assert_eq!(p.delivery, Delivery::Download);
    assert!(p.download_token.is_some());
    Ok(())
}

#[test]
fn refusal_cases_never_reach_a_writer() {
    let mut too_small = device();
    too_small.bytes = 1024;
    for (answers, flags, reason) in [
        (vec!["", "orchard"], vec![], "owner/repo"),
        (vec!["", "orchard/../api"], vec![], "valid GitHub"),
        (vec!["2", "bad/org"], vec![], "organization"),
        (
            vec!["", "orchard/api", "", "bad value"],
            vec![],
            "client ID",
        ),
        (vec!["", "orchard/api", "2", "bad value"], vec![], "token"),
        (
            vec!["", "orchard/api", "2", JOB, JOB],
            vec!["--private-release"],
            "different tokens",
        ),
        (vec!["2", "orchard", "2", JOB], vec![], "no restricted"),
        ([STANDARD, &["3", "7"]].concat(), vec![], "cancelled"),
        (
            [STANDARD, &["3", "", "erase 8C42"]].concat(),
            vec![],
            "confirmation",
        ),
        (
            [STANDARD, &["3", "", "ERASE 8C42 "]].concat(),
            vec![],
            "confirmation",
        ),
        ([STANDARD, &["3", "", ""]].concat(), vec![], "confirmation"),
        ([STANDARD, &["3", ""]].concat(), vec![], "no more input"),
    ] {
        let mut fixture = Fixture {
            drives: vec![too_small.clone(), device()],
            no_groups: true,
            ..Default::default()
        };
        let mut ui = Script::new(&answers);
        let err = run(&flags, &mut fixture, &mut ui).unwrap_err();
        assert!(err.to_string().contains(reason), "{err}");
        assert!(!fixture.events.iter().any(|e| e == "write"));
        assert!(!ui.transcript.contains("USB verified"));
    }
}

#[test]
fn failures_stop_the_sequence() {
    for mut fixture in [
        Fixture {
            drives: vec![device()],
            auth_fails: true,
            ..Default::default()
        },
        Fixture {
            drives: vec![device()],
            failed_file: true,
            ..Default::default()
        },
        Fixture {
            drives: vec![device()],
            transfer_fails: true,
            ..Default::default()
        },
        Fixture {
            drives: vec![device()],
            write_fails: true,
            ..Default::default()
        },
        Fixture {
            drives: vec![device(), device()],
            ..Default::default()
        },
    ] {
        let mut ui = Script::new(&[STANDARD, &["3", "", "ERASE 8C42"]].concat());
        assert!(run(&["--delivery", "download"], &mut fixture, &mut ui).is_err());
        assert!(!ui.transcript.contains("USB verified"));
        assert_eq!(
            fixture.events.iter().any(|e| e == "write"),
            fixture.write_fails
        );
        if fixture.auth_fails {
            assert_eq!(fixture.events, ["scan", "access"]);
        }
        if fixture.failed_file || fixture.transfer_fails {
            assert!(!fixture.events.iter().any(|e| e == "seal"));
        }
    }
}

#[test]
fn image_requires_a_verified_release_an_encrypted_profile_and_a_new_path() -> Result<()> {
    let dir = stage_cache()?;
    let root = dir.path().to_str().unwrap();
    let vault = dir.path().join("partition");
    let output = dir.path().join("new.img");
    let image = [
        "image",
        "--vault",
        vault.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ];
    let args = [
        &image[..],
        &[
            "--release-dir",
            root,
            "--tools",
            "node,native",
            "--delivery",
            "preload",
        ],
    ]
    .concat();
    let mut backend = Fixture::default();
    let mut script = Script::new(&[]);
    assert!(run(&image, &mut backend, &mut script).is_err());
    assert!(
        run(
            &[&args[..], &["--private-release"]].concat(),
            &mut backend,
            &mut script
        )
        .is_err()
    );
    assert!(run(&args, &mut backend, &mut script).is_err());
    fs::write(&vault, b"wrong")?;
    assert!(run(&args, &mut backend, &mut script).is_err());
    fs::write(&vault, vec![0; runfob_vault::VAULT_BYTES as usize])?;
    assert!(run(&args, &mut backend, &mut script).is_err());
    assert!(!output.exists());
    fs::write(&vault, runfob_vault::fixtures::image())?;
    run(&args, &mut backend, &mut script)?;
    assert!(run(&args, &mut backend, &mut script).is_err());
    let mut file = File::open(output)?;
    file.seek(SeekFrom::Start(512))?;
    let mut signature = [0; 8];
    file.read_exact(&mut signature)?;
    assert_eq!(&signature, b"EFI PART");
    assert!(script.transcript.contains("Verifying"));
    Ok(())
}

#[test]
fn plan_and_device_inventory_are_read_only() -> Result<()> {
    let mut fixture = Fixture::default();
    let mut ui = Script::new(&[]);
    assert!(dispatch(&args(&[]), false, &mut fixture, &mut ui, &mut vec![]).is_err());
    let plan = run(
        &[
            "plan",
            "--delivery",
            "download",
            "--workers",
            "auto",
            "--tools",
            "none",
        ],
        &mut fixture,
        &mut ui,
    )?;
    assert!(plan.contains("download at boot"));
    let installed = run(&["plan", "--tools", "node,python"], &mut fixture, &mut ui)?;
    assert!(installed.contains("efi, host, worker, node, python"));
    assert!(fixture.events.is_empty());
    assert!(ui.transcript.is_empty());
    assert!(run(&["devices"], &mut fixture, &mut ui)?.contains("No eligible"));
    fixture.drives = vec![device()];
    assert!(run(&["devices"], &mut fixture, &mut ui)?.contains("8C42"));
    let notices = ui.transcript.lines().collect::<Vec<_>>();
    assert_eq!(notices.len(), if cfg!(windows) { 2 } else { 0 });
    assert!(
        notices
            .iter()
            .all(|text| text.contains("only lists eligible drives"))
    );
    ui.transcript.clear();
    let dir = stage_cache()?;
    let local = ["plan", "--release-dir", dir.path().to_str().unwrap()];
    assert!(run(&local, &mut fixture, &mut ui)?.contains("bytes minimum"));
    assert!(
        dispatch(
            &args(&local),
            false,
            &mut System::default(),
            &mut ui,
            &mut vec![]
        )
        .is_err()
    );
    assert!(ui.transcript.is_empty());
    Ok(())
}

#[test]
fn parser_rejects_unsafe_or_ambiguous_values() {
    Args::command().debug_assert();
    for key in ["--password", "--token", "--passphrase", "--device"] {
        assert!(Args::try_parse_from(["runfob", "setup", key, "value"]).is_err());
    }
    for value in ["", "node,node", "none,node", "go", "node,", "node, rust"] {
        assert!(tools(value).is_err());
    }
    for value in ["", "-1", "0", "17", "+2", "never"] {
        assert!(workers(value).is_err());
    }
    assert_eq!(workers("16"), Ok(16));
    assert!(Args::try_parse_from(["runfob", "--delivery", "anything"]).is_err());
    assert_eq!(clean("abc\x1b[2J\u{202e}"), "abc�[2J�");
    assert_eq!(bundles(&[], Delivery::Preload), ["efi", "host", "worker"]);
    assert_eq!(size(10), "10 B");
    assert_eq!(size(1 << 10), "1.0 KiB");
    assert_eq!(size(1 << 20), "1.0 MiB");
    assert_eq!(size(1 << 30), "1.00 GiB");
}

#[test]
fn closed_terminal_stops_each_stage_before_commit() {
    // Replay the same script with the terminal lost at each successive interaction.
    let answers = [
        "2",
        "orchard",
        "2",
        JOB,
        "",
        ASSETS,
        "1,3",
        "2",
        "2",
        "2",
        "lab",
        "short",
        "3",
        "3",
        "4",
        "linux",
        "5",
        "2",
        "6",
        "none",
        "",
        PASSPHRASE,
        PASSPHRASE,
        "3",
        "3",
        "",
        "orchard/api",
        "2",
        "another-job-token",
        "3",
        "4",
        "none",
        "2",
        "3",
        "5",
        "",
        "3",
        "",
        "deliberately wrong",
    ];
    let replay = |disconnect_after| {
        let mut fixture = Fixture {
            drives: vec![device()],
            ..Default::default()
        };
        let mut dialog = Script::new(&answers);
        dialog.disconnect_after = disconnect_after;
        let err = run(&["--private-release"], &mut fixture, &mut dialog).unwrap_err();
        assert!(!fixture.events.iter().any(|e| e == "write"));
        (dialog, err.to_string())
    };
    let (baseline, error) = replay(None);
    assert!(error.contains("confirmation did not match"));
    assert!(baseline.transcript.contains("Duplicate or reserved label"));
    assert!(baseline.transcript.contains("for Wi-Fi"));
    for cut in 0..baseline.interactions {
        let (_, error) = replay(Some(cut));
        assert_eq!(error, "terminal disconnected", "after {cut} interactions");
    }
}

#[test]
fn helper_requires_the_exact_command_and_runs_once() {
    use std::{
        ffi::OsStr,
        process::ExitCode,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn peer() -> Result<()> {
        CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    for arg in [None, Some("setup"), Some("__write-device-extra")] {
        assert!(crate::helper_mode(arg.map(OsStr::new), peer).is_none());
    }
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
    let key = Some(OsStr::new("__write-device"));
    assert_eq!(crate::helper_mode(key, peer), Some(ExitCode::SUCCESS));
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);
    assert_eq!(
        crate::helper_mode(key, || bail!("no peer")),
        Some(ExitCode::FAILURE)
    );
}

#[test]
fn closed_outputs_cannot_hide_a_media_failure() -> Result<()> {
    use std::{ffi::OsStr, io};
    let mut broken = io::Cursor::new(&mut [0u8; 0][..]);
    let mut script = Script::new(&[]);
    assert!(
        dispatch(
            &args(&["devices"]),
            false,
            &mut Fixture::default(),
            &mut script,
            &mut broken
        )
        .is_err()
    );
    let mut disconnected = Fixture {
        scan_fails: true,
        ..Default::default()
    };
    let mut script = Script::new(&[]);
    script.disconnect_after = Some(2 + usize::from(cfg!(windows)));
    assert!(run(&[], &mut disconnected, &mut script).is_err());
    assert!(crate::plain_mode(true, true, false, None));
    assert!(crate::plain_mode(false, true, true, None));
    assert!(crate::plain_mode(
        false,
        true,
        false,
        Some(OsStr::new("dumb"))
    ));
    assert!(!crate::plain_mode(false, true, false, None));
    let interrupted = anyhow::Error::from(io::Error::from(io::ErrorKind::Interrupted));
    assert_eq!(crate::error_message(&interrupted), "setup cancelled");
    assert!(
        crate::error_message(&interrupted.context("incomplete drive")).contains("incomplete drive")
    );
    Ok(())
}

#[test]
fn local_adapters_fail_closed_before_network_or_hardware() -> Result<()> {
    let bad_scope = Scope::Repository {
        owner: String::new(),
        repo: "api".into(),
    };
    let empty = Secret::new("");
    let auth = Credential::Token {
        token: empty.clone(),
    };
    let mut native = System::default();
    assert!(native.installation(&bad_scope, "", &empty).is_err());
    assert!(native.groups("", &auth).is_err());
    assert!(native.check(&bad_scope, &auth).is_err());
    // Well-formed outer fields, deliberately unparseable fixture PEM. App
    // authentication must stop locally before constructing an HTTP request.
    let scope = Scope::Repository {
        owner: "orchard".into(),
        repo: "api".into(),
    };
    let invalid_key = Credential::App {
        client_id: "fixture".into(),
        installation_id: 1,
        private_key: Secret::new(TEST_KEY),
    };
    assert!(native.check(&scope, &invalid_key).is_err());
    assert!(native.release(None, Some(&empty)).is_err());

    let cache = stage_cache()?;
    let release = fixtures::release(EXAMPLE);
    let mut progress = 0;
    native.download(&release, "efi", cache.path(), Some(&empty), &mut |n| {
        progress = n
    })?;
    assert_eq!(progress, EXAMPLE.len() as u64);
    let mut fixture = Fixture {
        drives: vec![device()],
        ..Default::default()
    };
    let mut ui = Script::new(&[STANDARD, &["3", "", "ERASE 8C42"]].concat());
    run(&[], &mut fixture, &mut ui)?;
    assert!(native.seal(&fixture.profile.unwrap(), &empty).is_err());

    let partition = runfob_vault::fixtures::image();
    let image = Image {
        release: &release,
        dir: cache.path(),
        vault: &partition,
        tools: &[],
        delivery: Delivery::Download,
    };
    let out = cache.path().join("cancelled.img");
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    assert!(publish(&out, &image, &mut ui, &cancelled).is_err());
    assert!(!out.exists());
    assert!(crate::artifacts::regular(cache.path()).is_err());
    Ok(())
}

#[test]
fn verify_all_selected_files_before_image_creation() -> Result<()> {
    let cache = stage_cache()?;
    let vault = cache.path().join("encrypted");
    fs::write(&vault, runfob_vault::fixtures::image())?;
    fs::write(cache.path().join("worker.squashfs"), b"unexpected")?;
    let output = cache.path().join("new.img");
    let mut fixture = Fixture::default();
    let mut dialog = Script::new(&[]);
    let error = run(
        &[
            "image",
            "--release-dir",
            cache.path().to_str().unwrap(),
            "--vault",
            vault.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ],
        &mut fixture,
        &mut dialog,
    )
    .unwrap_err();
    assert!(error.to_string().contains("verify worker"));
    assert!(!output.exists());
    assert!(!fixture.events.iter().any(|e| e == "write"));
    Ok(())
}

#[test]
fn windows_requests_read_access_separately_and_public_downloads_explain_access() -> Result<()> {
    let mut dialog = Script::new(&[]);
    crate::inventory_notice(&mut dialog, false, true)?;
    crate::inventory_notice(&mut dialog, false, false)?;
    assert!(dialog.transcript.is_empty());
    crate::inventory_notice(&mut dialog, true, true)?;
    assert!(dialog.transcript.contains("separate approval"));
    crate::inventory_notice(&mut dialog, true, false)?;
    assert!(dialog.transcript.contains("only lists"));
    let mut fixture = Fixture {
        drives: vec![device()],
        ..Default::default()
    };
    let mut wizard = Script::new(&[STANDARD, &["3", "", "ERASE 8C42"]].concat());
    run(&[], &mut fixture, &mut wizard)?;
    let mut profile = fixture.profile.unwrap();
    let mut lost = Script::new(&["2"]);
    lost.disconnect_after = Some(4);
    let release = fixtures::release(EXAMPLE);
    assert!(
        crate::configure::configure_delivery(&mut lost, &release, &mut profile, false, &mut None)
            .is_err()
    );
    Ok(())
}
