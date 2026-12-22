use crate::{INDEX, MAX_INDEX, Release, SIGNATURE, fixtures, github, is_network_error};
use ed25519_dalek::Signer;
use runfob_core::{Secret, VERSION};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Read},
};
use tempfile::tempdir;
use ureq::{
    Agent, Body, SendBody,
    http::{Request, Response},
    middleware::MiddlewareNext,
};

fn signed(bytes: &[u8]) -> anyhow::Result<Release> {
    let sig = fixtures::signing_key().sign(bytes).to_bytes();
    Release::verify_with_key(bytes, &sig, &fixtures::public_key())
}

#[test]
fn the_signature_covers_the_exact_bytes_and_requires_a_trusted_key() {
    let release = fixtures::release(b"image");
    let mut json = release.json.clone();
    let mut sig = release.signature.clone();
    let key = fixtures::public_key();
    assert!(Release::verify(&json, &sig).is_err());
    assert!(Release::verify_with_key(&json, &sig[..63], &key).is_err());
    sig.push(0);
    assert!(Release::verify_with_key(&json, &sig, &key).is_err());
    sig.pop();
    sig[10] ^= 1;
    assert!(Release::verify_with_key(&json, &sig, &key).is_err());
    json.push(b'\n');
    assert!(Release::verify_with_key(&json, &release.signature, &key).is_err());
    assert_eq!(signed(&json).unwrap().json, json);
    assert!(
        Release::verify_with_key(b"bad JSON", &release.signature, &key)
            .unwrap_err()
            .to_string()
            .contains("signature")
    );
    assert!(signed(b"bad JSON").is_err());
    json.resize(MAX_INDEX as usize, b' ');
    assert!(signed(&json).is_ok());
    json.push(b' ');
    assert!(signed(&json).is_err());
}

#[test]
fn even_signed_documents_must_match_the_release_contract() {
    let release = fixtures::release(b"image");
    let valid = serde_json::to_value(&release.manifest).unwrap();
    let reject = |value: Value| {
        assert!(
            signed(&serde_json::to_vec(&value).unwrap()).is_err(),
            "{value}"
        );
    };
    reject(json!([1, VERSION, valid["components"]]));
    let mut positional = valid.clone();
    let efi = &valid["components"][0];
    positional["components"][0] = json!([
        efi["id"],
        efi["version"],
        efi["bytes"],
        efi["filename"],
        efi["sha256"],
        efi["label"]
    ]);
    reject(positional);
    for (field, value) in [
        ("schema", json!(2)),
        ("version", json!("old")),
        ("extra", json!(1)),
        ("components", json!([])),
    ] {
        let mut bad = valid.clone();
        bad[field] = value;
        reject(bad);
    }
    for (field, value) in [
        ("id", json!("host")),
        ("id", json!("typo")),
        ("bytes", json!(0)),
        ("bytes", json!(2_u64 << 30)),
        ("bytes", json!(-1)),
        ("bytes", json!("5")),
        ("filename", json!("../efi.img")),
        ("sha256", json!("short")),
        ("sha256", json!("A".repeat(64))),
        ("sha256", json!("g".repeat(64))),
        ("label", json!("tag,other")),
        ("label", json!("a".repeat(101))),
        ("version", json!("")),
        ("version", json!("1.2\nextra")),
        ("version", json!("a".repeat(129))),
        ("extra", json!(1)),
    ] {
        let mut bad = valid.clone();
        bad["components"][0][field] = value;
        reject(bad);
    }
    let text = String::from_utf8(release.json.clone()).unwrap();
    for field in [r#""version""#, r#""label""#] {
        let duplicate = text.replacen(field, &format!(r#"{field}:"", {field}"#), 1);
        assert!(signed(duplicate.as_bytes()).is_err());
    }
    let mut accepted = release.manifest.clone();
    accepted.components.reverse();
    accepted.components[0].version = "1.0.0-rc+debian~13".into();
    accepted.components[0].bytes = (2_u64 << 30) - 1;
    accepted.components[0].label = "linux_x64-1.0+build".into();
    accepted.components[1].label.clear();
    assert_eq!(
        signed(&serde_json::to_vec(&accepted).unwrap())
            .unwrap()
            .manifest,
        accepted
    );
    assert!(release.component("../bad").is_err());
}

#[test]
fn staging_retains_both_signed_records_and_never_clobbers_them() {
    let temp = tempdir().unwrap();
    let dir = temp.path().join("staging");
    let release = fixtures::release(b"payload");
    release.save(&dir).unwrap();
    assert_eq!(fs::read(dir.join(INDEX)).unwrap(), release.json);
    assert_eq!(fs::read(dir.join(SIGNATURE)).unwrap(), release.signature);
    assert!(
        Release::load(&dir)
            .unwrap_err()
            .to_string()
            .contains("signature")
    );
    assert!(fixtures::release(b"other").save(&dir).is_err());
    assert_eq!(fs::read(dir.join(INDEX)).unwrap(), release.json);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::write(dir.join(SIGNATURE), [0; 65]).unwrap();
    assert!(
        Release::load(&dir)
            .unwrap_err()
            .to_string()
            .contains("exceeds")
    );
    fs::write(dir.join(INDEX), vec![0; MAX_INDEX as usize + 1]).unwrap();
    assert!(
        Release::load(&dir)
            .unwrap_err()
            .to_string()
            .contains("65536")
    );
    fs::remove_file(dir.join(INDEX)).unwrap();
    assert!(Release::load(&dir).is_err());
    assert!(release.save(&dir).is_err());
    assert!(!dir.join(INDEX).exists());
    assert!(release.save(&dir.join(SIGNATURE)).is_err());
}

#[test]
fn partition_reads_stop_exactly_at_the_signed_extent() {
    let release = fixtures::release_with(|id| id.as_bytes().to_vec());
    let mut disk = Cursor::new(b"workerpadding");
    release.verify_reader("worker", &mut disk).unwrap();
    assert_eq!(disk.position(), 6);
    assert!(release.verify_reader("worker", &b"short"[..]).is_err());
    assert!(release.verify_reader("worker", &b"wrong!"[..]).is_err());
    assert!(release.verify_reader("other", &b""[..]).is_err());
}

#[test]
fn ipc_copy_handles_short_reads_and_stops_on_a_failed_write() {
    let release = fixtures::release(b"abc");
    let item = release.component("host").unwrap();
    let mut source = b"a".chain(&b"bcNEXT"[..]);
    let mut output = Vec::new();
    item.copy_verified(&mut source, &mut output, |_| {})
        .unwrap();
    assert_eq!(output, b"abc");
    let mut remaining = String::new();
    source.read_to_string(&mut remaining).unwrap();
    assert_eq!(remaining, "NEXT");
    let mut too_small = [0; 2];
    let error = item
        .copy_verified(&b"abc"[..], &mut too_small[..], |_| {
            panic!("incomplete write")
        })
        .unwrap_err();
    assert_eq!(
        error.downcast::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::WriteZero
    );
}

#[test]
fn verify_file_rejects_nonfiles_corruption_and_padding_and_rewinds() {
    let temp = tempdir().unwrap();
    let file = temp.path().join("efi.img");
    let release = fixtures::release(b"abc");
    assert!(release.verify_file("efi", temp.path()).is_err());
    for bytes in ["a", "abd", "abcd"] {
        fs::write(&file, bytes).unwrap();
        assert!(release.verify_file("efi", &file).is_err());
    }
    fs::write(&file, "abc").unwrap();
    release.verify_file("efi", &file).unwrap();
    let mut progress = Vec::new();
    let mut verified = release
        .open_verified("efi", &file, |n| progress.push(n))
        .unwrap();
    assert_eq!(progress, [3]);
    let mut read = String::new();
    verified.read_to_string(&mut read).unwrap();
    assert_eq!(read, "abc");
    #[cfg(unix)]
    {
        let link = temp.path().join("link.img");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(release.verify_file("efi", &link).is_err());
    }
}

// This middleware returns a synthetic response directly. No request can reach
// a socket or depend on a live release or an environment credential.
fn transport(reply: impl Fn(Request<SendBody>) -> Response<Body> + Send + Sync + 'static) -> Agent {
    Agent::config_builder()
        .middleware(move |request: Request<SendBody>, _: MiddlewareNext| {
            assert_eq!(request.method(), "GET");
            Ok(reply(request))
        })
        .build()
        .into()
}

fn data(bytes: impl Into<Vec<u8>>) -> Response<Body> {
    Response::new(Body::builder().data(bytes))
}
fn redirect(url: &str) -> Response<Body> {
    Response::builder()
        .status(302)
        .header("Location", url)
        .body(Body::builder().data(""))
        .unwrap()
}

#[test]
fn public_downloads_are_anonymous_and_pinned_to_the_build_version() {
    let cfg = github::agent();
    assert_eq!(cfg.config().max_redirects(), 0);
    assert!(cfg.config().https_only());
    assert!(!cfg.config().http_status_as_error());
    assert!(cfg.config().timeout_per_read().is_some());
    let expected = fixtures::release(b"abc");
    let served = expected.clone();
    let agent = transport(move |req| {
        assert!(!req.headers().contains_key("Authorization"));
        assert_eq!(req.headers()["Accept"], "application/octet-stream");
        assert_eq!(req.headers()["Accept-Encoding"], "identity");
        let base = format!("https://github.com/sandwichfarm/runfob/releases/download/v{VERSION}/");
        let url = req.uri().to_string();
        match url.strip_prefix(&base).unwrap() {
            "release.json" => data(served.json.clone()),
            "release.json.sig" => data(served.signature.clone()),
            _ => panic!("unexpected request"),
        }
    });
    let actual = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap();
    assert_eq!(actual.manifest, expected.manifest);
}

#[test]
fn private_asset_lookup_ignores_server_urls_and_never_forwards_a_token() {
    let release = fixtures::release(b"abc");
    let expected = release.json.clone();
    let agent = transport(move |req| {
        let uri = req.uri();
        if uri.host() == Some("release-assets.githubusercontent.com") {
            assert!(!req.headers().contains_key("Authorization"));
            assert!(!req.headers().contains_key("X-GitHub-Api-Version"));
            assert_eq!(uri.query(), Some("signed=example"));
            return data(release.json.clone());
        }
        assert_eq!(uri.host(), Some("api.github.com"));
        assert_eq!(req.headers()["Authorization"], "Bearer synthetic");
        assert!(req.headers()["Authorization"].is_sensitive());
        assert_eq!(req.headers()["X-GitHub-Api-Version"], "2026-03-10");
        let path = uri
            .path()
            .strip_prefix("/repos/sandwichfarm/runfob/releases/")
            .unwrap();
        if path == format!("tags/v{VERSION}") {
            assert_eq!(req.headers()["Accept"], "application/vnd.github+json");
            return data(
                json!({
                    "tag_name":format!("v{VERSION}"),
                    "assets":[
                        {"name":"release.json","id":10,"url":"https://elsewhere.invalid/"},
                        {"name":"release.json.sig","id":11}
                    ]
                })
                .to_string(),
            );
        }
        assert_eq!(req.headers()["Accept"], "application/octet-stream");
        match path {
            "assets/10" => {
                redirect("https://release-assets.githubusercontent.com/file?signed=example")
            }
            "assets/11" => data(release.signature.clone()),
            _ => panic!("unexpected request"),
        }
    });
    let actual = Release::fetch_from(
        agent,
        Some(&Secret::new("synthetic")),
        &fixtures::public_key(),
    )
    .unwrap();
    assert_eq!(actual.json, expected);
}

#[test]
fn private_metadata_and_credentials_are_bounded_and_validated() {
    for value in ["", "broken\r\nAuthorization: synthetic", "x y"] {
        assert!(Release::fetch(Some(&Secret::new(value))).is_err());
    }
    let tag = format!("v{VERSION}");
    for metadata in [
        "synthetic".into(),
        "x".repeat(1024 * 1024 + 1),
        json!({"tag_name":"incorrect","assets":[]}).to_string(),
        json!({"tag_name":tag,"assets":[]}).to_string(),
        json!({"tag_name":tag,"assets":[{"name":INDEX,"id":0}]}).to_string(),
        json!({"tag_name":tag,"assets":[{"name":INDEX,"id":1},{"name":INDEX,"id":2}]}).to_string(),
    ] {
        let agent = transport(move |req| {
            assert!(req.uri().path().contains("/tags/"));
            data(metadata.clone())
        });
        let error = Release::fetch_from(
            agent,
            Some(&Secret::new("synthetic")),
            &fixtures::public_key(),
        )
        .unwrap_err();
        assert!(!format!("{error:#}").contains("synthetic"));
        assert!(!is_network_error(&error));
    }
}

#[test]
fn unsafe_redirects_and_bad_responses_fail_without_disclosing_urls_or_bodies() {
    for url in [
        "http://objects.githubusercontent.com/file?private=test",
        "https://objects.githubusercontent.com.evil.invalid/file?private=test",
        "https://release-assets.githubusercontent.com@elsewhere.invalid/file?private=test",
        "https://elsewhere.invalid@objects.githubusercontent.com/file?private=test",
        "https://objects.githubusercontent.com:8443/file?private=test",
        "/relative?private=test",
        "invalid URL?private=test",
        "https://objects.githubusercontent.com/file?private=test",
    ] {
        let agent = transport(move |_| redirect(url));
        let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
        assert!(!format!("{error:#}").contains("private=test"));
    }
    for status in [206, 302, 401, 403, 404, 500] {
        let agent = transport(move |_| {
            Response::builder()
                .status(status)
                .body(Body::builder().data("secret error text"))
                .unwrap()
        });
        let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
        assert!(!format!("{error:#}").contains("secret error text"));
        assert_eq!(is_network_error(&error), status != 302);
    }
    let agent: Agent = Agent::config_builder()
        .middleware(|_: Request<SendBody>, _: MiddlewareNext| {
            Err(ureq::Error::Other("secret error text".into()))
        })
        .build()
        .into();
    let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
    assert!(!format!("{error:#}").contains("secret error text"));
    assert!(is_network_error(&error.context("boot")));
}

#[test]
fn rejected_network_streams_are_bounded_and_do_not_leak_sensitive_errors() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("private request query"))
        }
    }
    let agent = transport(|_| Response::new(Body::builder().reader(Broken)));
    let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
    assert!(!format!("{error:#}").contains("private request query"));
    assert!(is_network_error(&error.context("manifest download")));
    let agent = transport(|_| Response::new(Body::builder().reader(std::io::repeat(0))));
    let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
    assert!(error.to_string().contains("exceeds"));
    assert!(!is_network_error(&error));
    let agent = transport(|req| {
        if req.uri().path().ends_with(".sig") {
            data(vec![0; 65])
        } else {
            data("{}")
        }
    });
    let error = Release::fetch_from(agent, None, &fixtures::public_key()).unwrap_err();
    assert!(error.to_string().contains("exceeds"));
}

#[test]
fn download_publishes_only_complete_verified_files_and_revalidates_cache_hits() {
    let temp = tempdir().unwrap();
    let target = temp.path().join("node.squashfs");
    let payload = vec![0x5a; 131_073];
    let release = fixtures::release(&payload);
    let agent = transport(move |req| {
        assert!(req.uri().path().ends_with("/node.squashfs"));
        data(payload.clone())
    });
    let mut progress = Vec::new();
    let path = release
        .download_from(
            "node",
            temp.path(),
            None,
            &mut |n| {
                assert!(!target.exists());
                progress.push(n);
            },
            agent,
        )
        .unwrap();
    assert_eq!(progress, [65536, 131072, 131073]);
    assert_eq!(path, target);
    let mut cached = Vec::new();
    let path = release
        .download("node", temp.path(), None, |n| cached.push(n))
        .unwrap();
    assert_eq!(path, target);
    assert_eq!(cached, progress);
    fs::write(&target, b"do not replace").unwrap();
    assert!(release.download("node", temp.path(), None, |_| {}).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"do not replace");
}

#[test]
fn a_failed_transfer_leaves_no_partial_file_and_refuses_a_name_collision() {
    let temp = tempdir().unwrap();
    let release = fixtures::release(b"abc");
    for content in ["a", "abd", "abcd"] {
        let agent = transport(move |_| data(content));
        assert!(
            release
                .download_from("efi", temp.path(), None, &mut |_| {}, agent)
                .is_err()
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    let target = temp.path().join("efi.img");
    let agent = transport(|_| data("abc"));
    assert!(
        release
            .download_from(
                "efi",
                temp.path(),
                None,
                &mut |_| fs::write(&target, "keep me").unwrap(),
                agent
            )
            .is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"keep me");
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}
