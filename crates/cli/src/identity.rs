use crate::{
    artifacts::regular,
    backend::Backend,
    ui::{Kind, Ui, clean},
};
use anyhow::{Context, Result, ensure};
use runfob_core::{Credential, Profile, Scope, Secret};
use std::{io::Read, path::Path};
use zeroize::Zeroizing;

fn private_key(path: &Path) -> Result<Secret> {
    const LIMIT: u64 = 16 * 1024;
    let file = regular(path).context("could not open the GitHub App key as a regular file")?;
    let mut pem = Zeroizing::new(String::new());
    file.take(LIMIT + 1)
        .read_to_string(&mut pem)
        .context("expected a GitHub App PEM file")?;
    ensure!(
        (1..=LIMIT).contains(&(pem.len() as u64)),
        "expected a GitHub App key up to 16 KiB"
    );
    Ok(Secret::new(std::mem::take(&mut *pem)))
}

pub(crate) fn scope_name(scope: &Scope) -> String {
    match scope {
        Scope::Repository { owner, repo } => format!("{owner}/{repo}"),
        Scope::Organization { org, group_id } => format!("{org} · group {group_id}"),
    }
}

fn name(value: &str, repository: bool) -> bool {
    let extra: &[u8] = if repository { b"-_." } else { b"-" };
    !matches!(value, "" | "." | "..")
        && (repository || (!value.starts_with('-') && !value.ends_with('-')))
        && value.len() <= if repository { 100 } else { 39 }
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

fn scope(ui: &mut dyn Ui) -> Result<Scope> {
    if ui.choose(
        "Who can send jobs?",
        &[
            "One private repository".into(),
            "Restricted organization group".into(),
        ],
        0,
    )? == 0
    {
        let path = ui.input("Repository (owner/repo)", "")?;
        let (owner, repo) = path
            .split_once('/')
            .context("use owner/repo for a private repository")?;
        ensure!(
            name(owner, false) && name(repo, true),
            "use a valid GitHub owner/repo"
        );
        ui.show(
            Kind::Info,
            "Grant Administration · write on this repository only.",
        )?;
        Ok(Scope::Repository {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        })
    } else {
        let org = ui.input("Organization name", "")?;
        ensure!(name(&org, false), "use a valid GitHub organization name");
        ui.show(
            Kind::Info,
            "Grant Self-hosted runners · write. Choose a group restricted to private repositories.",
        )?;
        Ok(Scope::Organization { org, group_id: 0 })
    }
}

fn token(ui: &mut dyn Ui, prompt: &str) -> Result<Secret> {
    let value = ui.secret(prompt)?;
    ensure!(
        (1..=1024).contains(&value.expose().len())
            && value.expose().bytes().all(|c| c.is_ascii_graphic()),
        "expected a token without whitespace"
    );
    Ok(value)
}

fn separate(auth: &Credential, release: &Secret) -> Result<()> {
    if let Credential::Token { token } = auth {
        ensure!(
            token.expose() != release.expose(),
            "use different tokens for runner administration and release downloads"
        );
    }
    Ok(())
}

pub(crate) fn release_token(ui: &mut dyn Ui, auth: &Credential) -> Result<Secret> {
    ui.show(
        Kind::Info,
        "Use a separate fine-grained token with Contents · read on the release repository only.",
    )?;
    let release = token(ui, "Read-only release token")?;
    separate(auth, &release)?;
    Ok(release)
}

pub(crate) fn connect(
    ui: &mut dyn Ui,
    backend: &mut dyn Backend,
    release: Option<&Secret>,
) -> Result<(Scope, Credential)> {
    ui.show(Kind::Step, "02 / 08   Connect to GitHub")?;
    let mut scope = scope(ui)?;
    let choice = ui.choose(
        "Access for future boots",
        &[
            "Dedicated GitHub App · recommended".into(),
            "Expiring fine-grained personal access token".into(),
        ],
        0,
    )?;
    let auth = if choice == 0 {
        let client_id = ui.input("GitHub App client ID", "")?;
        ensure!(
            (1..=128).contains(&client_id.len())
                && client_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
            "expected a GitHub App client ID"
        );
        let path = ui.input("Path to the downloaded App private key (.pem)", "")?;
        let private_key = private_key(Path::new(&path))?;
        let installation_id = backend.installation(&scope, &client_id, &private_key)?;
        Credential::App {
            client_id,
            installation_id,
            private_key,
        }
    } else {
        Credential::Token {
            token: token(ui, "Fine-grained GitHub token")?,
        }
    };
    auth.validate()?;
    if let Some(value) = release {
        separate(&auth, value)?;
    }
    if let Scope::Organization { org, group_id } = &mut scope {
        let groups = backend.groups(org, &auth)?;
        ensure!(
            !groups.is_empty(),
            "no restricted runner groups available. Choose a private repository or restrict a group"
        );
        let names = groups
            .iter()
            .map(|group| format!("{} · {}", clean(&group.name), group.id))
            .collect::<Vec<_>>();
        let selected = ui.choose("Restricted runner group", &names, 0)?;
        *group_id = groups[selected].id;
    }
    scope.validate()?;
    backend.check(&scope, &auth)?;
    ui.show(
        Kind::Info,
        "Read access checked. GitHub checks write permission when workers register after unlock.",
    )?;
    Ok((scope, auth))
}

pub(crate) fn passphrase(ui: &mut dyn Ui, profile: &Profile) -> Result<Secret> {
    ui.show(Kind::Step, "06 / 08   Protect your profile")?;
    ui.show(Kind::Info, &format!(
        "Boot starts in US. Choose F1 US, F2 DE or F3 HU before typing. Changing layout clears the field.\nSaved layout · {}. Use 12–256 bytes you can type on the boot keyboard, without controls.\nOnly credentials and settings are encrypted. Boot files stay readable.\nIf you lose this passphrase, revoke the credentials and prepare a new drive.",
        profile.keyboard))?;
    loop {
        let passphrase = ui.secret("Boot passphrase")?;
        let value = passphrase.expose();
        if let Err(error) = runfob_vault::validate_passphrase(&passphrase) {
            ui.show(Kind::Warning, &error.to_string())?;
            continue;
        }
        let repeat = ui.secret("Repeat boot passphrase")?;
        if value == repeat.expose() {
            return Ok(passphrase);
        }
        ui.show(Kind::Warning, "Passphrases differ. Enter both again.")?;
    }
}

#[test]
fn app_key_length_is_checked_before_parsing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("app-key");
    for length in [0, 16 * 1024, 16 * 1024 + 1] {
        std::fs::write(&path, vec![b'X'; length])?;
        assert_eq!(private_key(&path).is_ok(), length == 16 * 1024);
    }
    Ok(())
}
