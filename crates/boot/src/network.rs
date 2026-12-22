use crate::command::run;
use anyhow::{Context, Result, ensure};
use runfob_core::Wifi;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const PROFILES: &str = "/run/NetworkManager/system-connections";
const PROFILE: &str = "runfob.nmconnection";
// Stable only within this machine. Replacing the same connection makes retries idempotent.
const UUID: &str = "163f69fa-eb81-4a05-9f7b-8dad97413cdb";

/// The image already runs NetworkManager and allows automatic Ethernet connections.
/// Keep the optional Wi-Fi profile in root-only tmpfs so the radio can reconnect
/// after interruptions. Powering down the live OS discards the profile.
pub fn network(wifi: Option<&Wifi>) -> Result<()> {
    if let Some(wifi) = wifi {
        activate(wifi, Path::new(PROFILES), 0, &mut run)?;
    }
    Ok(())
}

fn activate(
    wifi: &Wifi,
    dir: &Path,
    owner: u32,
    execute: &mut dyn FnMut(&str, &[&str], Duration) -> bool,
) -> Result<()> {
    wifi.validate()?;
    ensure!(
        fs::symlink_metadata(dir)
            .is_ok_and(|m| m.is_dir() && m.uid() == owner && m.mode() & 0o077 == 0),
        "Wi-Fi runtime directory is missing or unsafe"
    );
    let target = dir.join(PROFILE);
    let path = target.to_str().context("Invalid runtime path")?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(keyfile(wifi).as_bytes())?;
    tmp.persist(target.as_path()).map_err(|e| e.error)?;
    ensure!(
        execute(
            "/usr/bin/nmcli",
            &["--wait", "5", "connection", "load", path],
            Duration::from_secs(8)
        ),
        "NetworkManager could not load Wi-Fi settings"
    );
    ensure!(
        execute(
            "/usr/bin/nmcli",
            &["--wait", "22", "connection", "up", "uuid", UUID],
            Duration::from_secs(27)
        ),
        "Wi-Fi did not connect. Check the network and password, or connect Ethernet."
    );
    Ok(())
}

/// Use NetworkManager's byte-list SSID format. This also handles names that
/// themselves look like byte lists, plus leading spaces and literal backslashes.
/// The PSK is a scalar GLib keyfile string, with spaces and backslashes escaped.
fn keyfile(wifi: &Wifi) -> Zeroizing<String> {
    let mut body = Zeroizing::new(String::with_capacity(768));
    write!(body, "[connection]\nid=runfob\nuuid={UUID}\ntype=wifi\nautoconnect=true\nautoconnect-retries=0\n\n[wifi]\nmode=infrastructure\nssid=").unwrap();
    for byte in wifi.ssid.bytes() {
        write!(body, "{byte};").unwrap();
    }
    body.push_str("\n\n[wifi-security]\nkey-mgmt=wpa-psk\nproto=rsn;\npsk=");
    for ch in wifi.password.expose().chars() {
        match ch {
            ' ' => body.push_str("\\s"),
            '\\' => body.push_str("\\\\"),
            other => body.push(other),
        }
    }
    body.push_str("\n\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n");
    body
}

#[cfg(test)]
mod tests;
