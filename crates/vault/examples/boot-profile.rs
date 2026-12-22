//! Generate a disposable boot-test fixture. The passphrase and token are
//! intentionally public. Never use this example to prepare a real worker.
#![forbid(unsafe_code)]

use anyhow::{Context, Result, bail, ensure};
use runfob_core::{Credential, Delivery, Profile, Scope, Secret, Settings, VERSION};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const USAGE: &str =
    "Usage: boot-profile NEW_PATH preload|download [comma-separated-tool-ids-or-none]";
const DEMO_PASSPHRASE: &str = "runfob demo only";

fn demo(delivery: &str, tools: &str) -> Result<Profile> {
    let delivery = match delivery {
        "preload" => Delivery::Preload,
        "download" => Delivery::Download,
        _ => bail!(USAGE),
    };
    let tools = match tools {
        "none" => vec![],
        ids => ids.split(',').map(String::from).collect(),
    };
    let profile = Profile {
        schema: 1,
        generation: 1,
        // Stable v4 fixture ID so boot logs can be compared between test runs.
        id: "d6f2c423-e164-43a9-ae22-5ae930ba223f".into(),
        version: VERSION.into(),
        scope: Scope::Repository {
            owner: "sandwichfarm".into(),
            repo: "runfob".into(),
        },
        credential: Credential::Token {
            token: Secret::new("intentionally-invalid-runfob-boot-test-token"),
        },
        wifi: None,
        keyboard: "us".into(),
        labels: vec![],
        tools,
        delivery,
        settings: Settings {
            workers: 1,
            ..Settings::default()
        },
        download_token: None,
        history: vec![],
    };
    profile.validate()?;
    Ok(profile)
}

fn write_fixture(path: &Path, profile: &Profile) -> Result<()> {
    // All writes go to a new regular file in the destination directory. Publish
    // without replacing anything, including a symlink, even if a race occurs.
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory)?;
    let bytes = runfob_vault::create(profile, &Secret::new(DEMO_PASSPHRASE))?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .context("Could not publish a new boot fixture")?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().context(USAGE)?);
    let delivery = args.next().context(USAGE)?;
    let tools = args.next().unwrap_or_else(|| "none".into());
    ensure!(args.next().is_none(), USAGE);
    let profile = demo(
        delivery.to_str().context(USAGE)?,
        tools.to_str().context(USAGE)?,
    )?;
    write_fixture(&path, &profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};

    #[test]
    fn only_known_tool_ids_and_modes_are_allowed() -> Result<()> {
        assert!(demo("preload", "none")?.tools.is_empty());
        assert_eq!(demo("download", "node,python")?.tools, ["node", "python"]);
        for invalid in ["", "node,node", "none,rust", "other"] {
            assert!(demo("preload", invalid).is_err());
        }
        assert!(demo("other", "none").is_err());
        Ok(())
    }

    #[test]
    fn boot_fixture_unlocks_and_never_replaces_a_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("vault");
        let p = demo("preload", "rust")?;
        write_fixture(&path, &p)?;
        let mut file = File::open(&path)?;
        assert!(file.metadata()?.is_file());
        let loaded = runfob_vault::unlock(&mut file, &Secret::new(DEMO_PASSPHRASE))?;
        assert_eq!(serde_json::to_value(loaded)?, serde_json::to_value(&p)?);
        let before = fs::read(&path)?;
        assert!(write_fixture(&path, &p).is_err());
        assert!(before == fs::read(&path)?);
        Ok(())
    }
}
