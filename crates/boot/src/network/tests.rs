use super::*;
use runfob_core::Secret;
use std::os::unix::fs::{PermissionsExt, symlink};
use tempfile::{TempDir, tempdir};

fn private() -> (TempDir, u32) {
    let dir = tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let owner = fs::metadata(dir.path()).unwrap().uid();
    (dir, owner)
}

fn profile() -> Wifi {
    Wifi {
        ssid: " 1;Ø# ".into(),
        password: Secret::new(" a#;=\\s b "),
    }
}

#[test]
fn wired_does_not_need_a_keyfile_and_invalid_profiles_fail_early() {
    assert!(network(None).is_ok());
    let mut invalid = profile();
    invalid.ssid = "invalid\n[connection]".into();
    assert!(network(Some(&invalid)).is_err());
    invalid.ssid = "network".into();
    invalid.password = Secret::new("password\n[connection]");
    assert!(network(Some(&invalid)).is_err());
}

#[test]
fn keyfile_preserves_unusual_names_and_secrets_without_exposing_arguments() {
    let (dir, owner) = private();
    let wifi = profile();
    let mut calls = vec![];
    activate(&wifi, dir.path(), owner, &mut |program, args, timeout| {
        assert_eq!(program, "/usr/bin/nmcli");
        assert!(timeout <= Duration::from_secs(27));
        calls.push(args.join(" "));
        true
    })
    .unwrap();
    let path = dir.path().join(PROFILE);
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    let contents = fs::read_to_string(&path).unwrap();
    assert_eq!(contents, include_str!("../../tests/network.fixture"));
    assert!(contents.contains("ssid=32;49;59;195;152;35;32;\n"));
    assert!(contents.contains("psk=\\sa#;=\\\\s\\sb\\s\n"));
    assert!(contents.contains("key-mgmt=wpa-psk"));
    assert!(contents.contains("proto=rsn;"));
    assert_eq!(
        calls,
        [
            format!("--wait 5 connection load {}", path.display()),
            format!("--wait 22 connection up uuid {UUID}")
        ]
    );
    for call in &calls {
        assert!(!call.contains(&wifi.ssid));
        assert!(!call.contains(wifi.password.expose()));
    }
}

#[test]
fn errors_are_public_and_retries_replace_existing_credentials() {
    let (dir, owner) = private();
    let mut wifi = profile();
    let first = activate(&wifi, dir.path(), owner, &mut |_, _, _| false).unwrap_err();
    assert!(first.to_string().contains("load"));
    let old = fs::read_to_string(dir.path().join(PROFILE)).unwrap();
    wifi.password = Secret::new("A".repeat(64));
    let second = activate(&wifi, dir.path(), owner, &mut |_, args, _| {
        args.contains(&"load")
    })
    .unwrap_err();
    assert!(second.to_string().contains("connect"));
    assert!(!second.to_string().contains(wifi.password.expose()));
    let updated = fs::read_to_string(dir.path().join(PROFILE)).unwrap();
    assert_ne!(old, updated);
    assert!(updated.contains(&format!("psk={}\n", wifi.password.expose())));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn unsafe_directories_and_symlinks_are_rejected_before_credentials_are_written() {
    let (dir, owner) = private();
    let link = dir.path().join("link");
    symlink(dir.path(), &link).unwrap();
    for (path, uid) in [(&link as &Path, owner), (dir.path(), owner.wrapping_add(1))] {
        assert!(activate(&profile(), path, uid, &mut |_, _, _| panic!()).is_err());
    }
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(activate(&profile(), dir.path(), owner, &mut |_, _, _| panic!()).is_err());
    assert!(!dir.path().join(PROFILE).exists());
}

#[test]
fn atomic_replace_does_not_follow_existing_profile_symlinks() {
    let (dir, owner) = private();
    let target = dir.path().join("unrelated");
    fs::write(&target, b"preserve").unwrap();
    let link = dir.path().join(PROFILE);
    symlink(&target, &link).unwrap();
    activate(&profile(), dir.path(), owner, &mut |_, _, _| true).unwrap();
    assert!(!link.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"preserve");
}

#[test]
fn failed_publish_leaves_no_temporary_credentials() {
    let (dir, owner) = private();
    let path = dir.path().join(PROFILE);
    fs::create_dir(&path).unwrap();
    assert!(activate(&profile(), dir.path(), owner, &mut |_, _, _| panic!()).is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_runtime_paths_fail_before_publishing() {
    use std::os::unix::ffi::OsStrExt;
    let (dir, owner) = private();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"\xff"));
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(activate(&profile(), &path, owner, &mut |_, _, _| panic!()).is_err());
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
}
