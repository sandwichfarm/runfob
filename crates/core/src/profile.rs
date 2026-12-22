use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::fmt;
use zeroize::ZeroizeOnDrop;

pub const MAX_WORKERS: u8 = 16;
pub const TOOLS: [&str; 4] = ["node", "python", "rust", "native"];
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The profile wire format uses plain strings inside authenticated encryption.
/// Avoid including the value in errors, logs, or command lines.
#[derive(Clone, Serialize, Deserialize, ZeroizeOnDrop)]
#[serde(transparent)]
pub struct Secret(String);
impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Repository { owner: String, repo: String },
    Organization { org: String, group_id: u64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Credential {
    Token {
        token: Secret,
    },
    App {
        client_id: String,
        installation_id: u64,
        private_key: Secret,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    #[default]
    Preload,
    Download,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wifi {
    pub ssid: String,
    pub password: Secret,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Zero means automatic. Pause is a separate, transient control.
    pub workers: u8,
    pub sound: bool,
    pub compact: bool,
    pub reduce_motion: bool,
    pub keep_history: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    pub generation: u64,
    pub id: String,
    pub version: String,
    pub scope: Scope,
    pub credential: Credential,
    pub wifi: Option<Wifi>,
    pub keyboard: String,
    pub labels: Vec<String>,
    pub tools: Vec<String>,
    pub delivery: Delivery,
    pub settings: Settings,
    /// Optional access to a private release only. Never reuse the job credential.
    #[serde(default)]
    pub download_token: Option<Secret>,
    #[serde(default)]
    pub history: Vec<crate::Run>,
}

/// Validate an owner and repository before interpolating them into a GitHub URL.
impl Scope {
    pub fn validate(&self) -> Result<()> {
        let owner = match self {
            Self::Repository { owner, repo } => {
                ensure!(
                    identifier(repo, 100) && repo != "." && repo != "..",
                    "Expected a repository name of up to 100 ASCII letters, numbers, dots, underscores or hyphens"
                );
                owner
            }
            Self::Organization { org, group_id } => {
                ensure!(*group_id > 0, "Select a restricted runner group");
                org
            }
        };
        ensure!(
            (1..=39).contains(&owner.len())
                && !owner.starts_with('-')
                && !owner.ends_with('-')
                && owner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Expected a GitHub account or organization name"
        );
        Ok(())
    }
}

fn identifier(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn token_valid(value: &Secret) -> bool {
    let v = value.expose();
    (1..=1024).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_graphic())
}

impl Credential {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Token { token } => {
                ensure!(token_valid(token), "Enter a GitHub token without spaces")
            }
            Self::App {
                client_id,
                installation_id,
                private_key,
            } => {
                ensure!(
                    identifier(client_id, 128),
                    "Expected a GitHub App client ID"
                );
                ensure!(*installation_id != 0, "Expected a positive installation ID");
                let pem = private_key.expose().trim();
                ensure!(
                    private_key.expose().len() <= 32768
                        && ["RSA PRIVATE KEY", "PRIVATE KEY"].iter().any(|kind| {
                            pem.strip_prefix(&format!("-----BEGIN {kind}-----"))
                                .and_then(|v| v.strip_suffix(&format!("-----END {kind}-----")))
                                .is_some_and(|body| !body.trim().is_empty())
                        }),
                    "Expected a PEM-encoded GitHub App RSA private key"
                );
            }
        }
        Ok(())
    }
}

impl Wifi {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=32).contains(&self.ssid.len()) && !self.ssid.chars().any(char::is_control),
            "Expected a Wi-Fi network name of 1 to 32 bytes"
        );
        let p = self.password.expose().as_bytes();
        ensure!(
            ((8..=63).contains(&p.len()) && p.iter().all(|b| (32..=126).contains(b)))
                || (p.len() == 64 && p.iter().all(u8::is_ascii_hexdigit)),
            "Use 8–63 printable ASCII characters or 64 hex digits for Wi-Fi"
        );
        Ok(())
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.workers <= MAX_WORKERS,
            "The worker limit must be automatic or 1–{MAX_WORKERS}"
        );
        Ok(())
    }
}

pub const MAX_RUNS: usize = 100;
pub const MAX_SAMPLES: usize = 120;
pub const MAX_STEPS: usize = 100;

pub fn validate_tools(tools: &[String]) -> Result<()> {
    for (i, tool) in tools.iter().enumerate() {
        ensure!(
            TOOLS.contains(&tool.as_str()) && !tools[..i].contains(tool),
            "Unknown or duplicate toolkit"
        );
    }
    Ok(())
}

pub fn validate_labels(labels: &[String]) -> Result<()> {
    ensure!(labels.len() <= 32, "Use at most 32 custom labels");
    let mut seen: std::collections::HashSet<String> = ["self-hosted", "linux", "x64", "runfob"]
        .into_iter()
        .map(String::from)
        .collect();
    for label in labels {
        ensure!(
            (1..=64).contains(&label.len())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b)),
            "Use 1–64 ASCII letters, digits or . _ - + per label"
        );
        ensure!(
            seen.insert(label.to_ascii_lowercase()),
            "Duplicate or reserved label"
        );
    }
    Ok(())
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema == 1, "Unsupported profile schema");
        ensure!(self.generation > 0, "Invalid profile generation");
        ensure!(
            uuid::Uuid::parse_str(&self.id).is_ok_and(|id| {
                id.get_version() == Some(uuid::Version::Random)
                    && id.get_variant() == uuid::Variant::RFC4122
                    && id.to_string() == self.id
            }),
            "Invalid profile ID"
        );
        ensure!(
            self.version == VERSION,
            "This profile belongs to a different runfob release"
        );
        self.scope.validate()?;
        self.credential.validate()?;
        self.settings.validate()?;
        validate_tools(&self.tools)?;
        validate_labels(&self.labels)?;
        ensure!(
            matches!(self.keyboard.as_str(), "us" | "de" | "hu"),
            "Choose us, de or hu for the keyboard"
        );
        if let Some(wifi) = &self.wifi {
            wifi.validate()?;
        }
        if let Some(t) = &self.download_token {
            ensure!(
                self.delivery == Delivery::Download && token_valid(t),
                "Invalid private download token"
            );
            if let Credential::Token { token } = &self.credential {
                ensure!(
                    t.expose() != token.expose(),
                    "Use a separate read-only token for release downloads"
                );
            }
        }
        ensure!(self.history.len() <= MAX_RUNS, "Too many saved runs");
        for run in &self.history {
            run.validate()?;
        }
        Ok(())
    }
}
