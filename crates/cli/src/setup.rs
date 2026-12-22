use crate::{
    args::Args,
    artifacts::{Destination, bundles, bytes, check_output, check_space, size, sizes, stage},
    backend::Backend,
    configure::{configure_delivery, configure_tools, defaults, defaults_summary},
    identity::{connect, passphrase, release_token, scope_name},
    ui::{Kind, Ui, clean},
};
use anyhow::{Context, Result, bail, ensure};
use runfob_core::{Credential, Delivery, Profile, Secret, Settings, VERSION};
use runfob_devices::Device;
use runfob_media::{Image, minimum_bytes};
use runfob_release::Release;
use runfob_vault::VAULT_BYTES;
use std::{env, path::PathBuf};
use uuid::Uuid;

fn discover(ui: &mut dyn Ui, backend: &mut dyn Backend) -> Result<Vec<Device>> {
    match backend.devices() {
        Ok(devices) => Ok(devices),
        Err(e) => {
            ui.show(
                Kind::Warning,
                &format!(
                    "USB scan unavailable · {}. You can still create an image.",
                    clean(&e.to_string())
                ),
            )?;
            Ok(vec![])
        }
    }
}

fn host(ui: &mut dyn Ui, backend: &mut dyn Backend) -> Result<()> {
    ui.show(Kind::Start, &format!("runfob  ›  setup   {VERSION}"))?;
    ui.show(Kind::Step, "01 / 08   Check this computer")?;
    crate::inventory_notice(ui, cfg!(windows), true)?;
    let devices = discover(ui, backend)?;
    let free = fs4::available_space(env::temp_dir()).context("cannot measure temporary storage")?;
    ui.show(Kind::Info, &format!(
        "{} · {} · {} free for staging · {} eligible USB drive{}\nBoot target · x86-64 UEFI PC. Check USB boot and Secure Boot compatibility.",
        env::consts::OS, env::consts::ARCH, size(free), devices.len(), if devices.len() == 1 { "" } else { "s" }))?;
    ui.show(Kind::Warning, "Use only reviewed private workflows. Jobs can execute code on their workers.\nDocker and service containers are unavailable. Ctrl+C cancels setup before writing.")
}

fn destination(ui: &mut dyn Ui, backend: &mut dyn Backend, capacity: u64) -> Result<Destination> {
    ui.show(Kind::Step, "07 / 08   Select a destination")?;
    loop {
        let mut drives = discover(ui, backend)?;
        drives.retain(|d| d.bytes >= capacity);
        ui.show(
            Kind::Info,
            &format!(
                "Minimum {}. Only eligible whole USB drives are shown.",
                size(capacity)
            ),
        )?;
        let mut items = vec!["Create a new disk image".into(), "Refresh USB list".into()];
        items.extend(drives.iter().map(|d| clean(&d.label())));
        let choice = ui.choose("Destination · no USB drive selected", &items, 0)?;
        match choice {
            0 => {
                let path = PathBuf::from(ui.input("New image path", "runfob.img")?);
                if let Err(e) = check_output(&path, capacity) {
                    ui.show(Kind::Warning, &clean(&e.to_string()))?;
                    continue;
                }
                return Ok(Destination::File(path));
            }
            1 => continue,
            i => {
                let device = drives.swap_remove(i - 2);
                ensure!(
                    drives
                        .iter()
                        .all(|d| d.confirmation() != device.confirmation()),
                    "two drives share a serial suffix. Disconnect the other drive and restart setup"
                );
                return Ok(Destination::Usb(device));
            }
        }
    }
}

fn review(
    ui: &mut dyn Ui,
    profile: &Profile,
    release: &Release,
    target: &Destination,
) -> Result<usize> {
    ui.show(Kind::Step, "08 / 08   Review before writing")?;
    let access = match profile.credential {
        Credential::App { .. } => "GitHub App",
        Credential::Token { .. } => "fine-grained token",
    };
    let placement = match profile.delivery {
        Delivery::Preload => "preload on USB",
        Delivery::Download if profile.download_token.is_some() => "private download at boot",
        Delivery::Download => "public download at boot",
    };
    let tools = if profile.tools.is_empty() {
        "base only".into()
    } else {
        profile.tools.join(", ")
    };
    ui.show(Kind::Info, &format!(
        "GitHub        {} · {access}\nToolkits      {tools}\nDelivery      {placement}\nDefaults      {}\nProfile       encrypted at rest · passphrases match\nDestination   {}\n{}",
        scope_name(&profile.scope), defaults_summary(profile), target.label(), sizes(release, &profile.tools, profile.delivery)?))?;
    if matches!(target, Destination::Usb(_)) {
        ui.show(Kind::Warning, "Writing this USB drive erases every volume on it. A typed confirmation follows verification.")?;
    }
    ui.choose(
        "Review · edits require a fresh destination selection",
        &[
            "Verify the release and prepare the profile".into(),
            "Change destination".into(),
            "Edit GitHub access".into(),
            "Edit toolkits and placement".into(),
            "Edit boot defaults".into(),
            "Change passphrase".into(),
            "Cancel setup".into(),
        ],
        0,
    )
}

fn approve(ui: &mut dyn Ui, target: &Destination) -> Result<String> {
    let Destination::Usb(device) = target else {
        return Ok(String::new());
    };
    let expected = device.confirmation();
    ensure!(
        clean(&expected) == expected,
        "this drive cannot be identified safely"
    );
    ui.show(Kind::Warning, &format!(
        "All data on {} will be lost.\nLeave the USB connected until verification and ejection finish.",
        target.label()))?;
    let answer = ui.input(
        &format!("Type {expected} exactly to erase this USB drive"),
        "",
    )?;
    ensure!(
        answer == expected,
        "confirmation did not match. No disk was opened for writing"
    );
    Ok(answer)
}

struct Session {
    profile: Profile,
    release: Release,
    token: Option<Secret>,
    unlock: Secret,
}

impl Session {
    fn start(args: &Args, ui: &mut dyn Ui, backend: &mut dyn Backend) -> Result<Self> {
        let (scope, credential) = connect(ui, backend, None)?;
        let mut token = if args.private_release && args.release_dir.is_none() {
            Some(release_token(ui, &credential)?)
        } else {
            None
        };
        ui.show(Kind::Info, "Checking the signed release manifest…")?;
        let release = backend.release(args.release_dir.as_deref(), token.as_ref())?;
        let mut profile = Profile {
            schema: 1,
            generation: 1,
            id: Uuid::new_v4().to_string(),
            version: VERSION.into(),
            scope,
            credential,
            wifi: None,
            keyboard: "us".into(),
            labels: vec![],
            tools: args.tools.clone().unwrap_or_default().0,
            delivery: args.delivery.unwrap_or_default(),
            settings: Settings {
                workers: args.workers.unwrap_or_default(),
                ..Default::default()
            },
            download_token: None,
            history: vec![],
        };
        configure_tools(ui, &release, &mut profile)?;
        configure_delivery(ui, &release, &mut profile, args.private_release, &mut token)?;
        defaults(ui, &mut profile)?;
        profile.validate()?;
        let unlock = passphrase(ui, &profile)?;
        Ok(Self {
            profile,
            release,
            token,
            unlock,
        })
    }

    fn select(
        &mut self,
        args: &Args,
        ui: &mut dyn Ui,
        backend: &mut dyn Backend,
    ) -> Result<Destination> {
        let profile = &mut self.profile;
        loop {
            profile.validate()?;
            let capacity = minimum_bytes(&self.release, &profile.tools, profile.delivery)?;
            let target = destination(ui, backend, capacity)?;
            match review(ui, profile, &self.release, &target)? {
                0 => return Ok(target),
                1 => continue,
                2 => {
                    (profile.scope, profile.credential) = connect(ui, backend, self.token.as_ref())?
                }
                3 => {
                    configure_tools(ui, &self.release, profile)?;
                    configure_delivery(
                        ui,
                        &self.release,
                        profile,
                        args.private_release,
                        &mut self.token,
                    )?;
                }
                4 => {
                    let old = profile.keyboard.clone();
                    defaults(ui, profile)?;
                    if old != profile.keyboard {
                        self.unlock = passphrase(ui, profile)?;
                    }
                }
                5 => self.unlock = passphrase(ui, profile)?,
                _ => bail!("setup cancelled. No disk was opened for writing"),
            }
        }
    }

    fn finish(
        self,
        args: &Args,
        ui: &mut dyn Ui,
        backend: &mut dyn Backend,
        target: &Destination,
    ) -> Result<()> {
        let ids = bundles(&self.profile.tools, self.profile.delivery);
        let staged = stage(
            &self.release,
            &ids,
            args.release_dir.as_deref(),
            self.token.as_ref(),
            backend,
            ui,
        )?;
        if matches!(target, Destination::Usb(_)) {
            // The helper stages a second copy on its own volume. Measuring after
            // the first copy handles both separate and shared temporary volumes.
            let staging = runfob_devices::staging_parent()?;
            check_space(&staging, bytes(&self.release, &ids)? + VAULT_BYTES)?;
        }
        ui.show(Kind::Info, "Encrypting the profile and testing unlock…")?;
        let vault = backend.seal(&self.profile, &self.unlock)?;
        let tools = self.profile.tools.clone();
        let delivery = self.profile.delivery;
        // The narrow writer needs only signed files and an already encrypted profile.
        drop(self.profile);
        drop(self.token);
        drop(self.unlock);
        let image = Image {
            release: &self.release,
            dir: staged.path(),
            vault: &vault,
            tools: &tools,
            delivery,
        };
        ui.show(Kind::Info, "Profile verified. Downloads complete.")?;
        let confirmation = approve(ui, target)?;
        backend.write(target, &confirmation, &image, ui)?;
        let finish = match target {
            Destination::Usb(_) => "USB verified and ejected. Boot it on your UEFI PC and unlock once to start workers.".into(),
            Destination::File(_) => format!("Verified {}. Write the image to a USB drive before booting.", target.label()),
        };
        ui.show(Kind::Finish, &finish)
    }
}

pub(crate) fn setup(args: &Args, backend: &mut dyn Backend, ui: &mut dyn Ui) -> Result<()> {
    host(ui, backend)?;
    let mut setup = Session::start(args, ui, backend)?;
    let target = setup.select(args, ui, backend)?;
    setup.finish(args, ui, backend, &target)
}

#[test]
fn ambiguous_serial_cannot_produce_a_confirmation_prompt() {
    let mut device = crate::tests::device();
    device.serial = "01\u{202e}234".into();
    let mut ui = crate::tests::Script::new(&[]);
    let error = approve(&mut ui, &Destination::Usb(device)).unwrap_err();
    assert!(error.to_string().contains("identified safely"));
    assert!(ui.transcript.is_empty());
}
