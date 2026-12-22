//! A blocking GitHub.com client for a pool of disposable Actions runners.
//!
//! Use a distinct random name for every JIT registration. On an uncertain
//! response, reconcile it with [Client::find] before attempting another POST.
#![forbid(unsafe_code)]

mod auth;
mod history;
mod http;

use auth::Auth;
use base64::{Engine as _, engine::general_purpose::STANDARD};
pub use history::JobReport;
use http::{Transport, request};
use runfob_core::{Credential, Scope, Secret};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::time::Duration;
use ureq::http::Method;
use zeroize::Zeroizing;

pub type Result<T> = std::result::Result<T, Error>;

/// Deliberately excludes response bodies, request URLs and upstream error chains.
#[derive(Debug, thiserror::Error, PartialEq, Eq, serde::Serialize, Deserialize)]
pub enum Error {
    #[error("The GitHub broker stopped responding. Restart the host service")]
    BrokerStopped,
    #[error("Invalid GitHub repository or runner group")]
    InvalidScope,
    #[error("Invalid GitHub token or GitHub App credentials")]
    InvalidCredential,
    #[error("Invalid runner name, ID, labels or job identity")]
    InvalidInput,
    #[error("Sync the system clock before connecting to GitHub")]
    Clock,
    #[error("Check the network, clock and TLS connection to GitHub")]
    Network,
    #[error("GitHub rejected the credential. Check the clock and renew access")]
    Authentication,
    #[error("Check GitHub permissions, organization approval and IP policy")]
    Forbidden,
    #[error("GitHub could not find the resource or access is restricted")]
    NotFound,
    #[error("GitHub rate limit reached. Retry after {0:?}")]
    RateLimited(Duration),
    #[error("GitHub is temporarily unavailable (HTTP {0})")]
    Server(u16),
    #[error("GitHub rejected the request (HTTP {0})")]
    Rejected(u16),
    #[error("GitHub returned an incomplete or inconsistent response")]
    Malformed,
    #[error(
        "Select a private repository or a runner group restricted to selected private repositories"
    )]
    UnsafeTarget,
    #[error("Registration may have succeeded. Check the runner name before retrying")]
    Uncertain,
    #[error("Runner identity could not be verified. No changes were made")]
    IdentityMismatch,
    #[error("Runner is busy. Wait for the job to finish")]
    Busy,
}

impl Error {
    pub fn cooldown(&self) -> Option<Duration> {
        match self {
            Self::RateLimited(delay) => Some(*delay),
            _ => None,
        }
    }

    pub fn uncertain(&self) -> bool {
        matches!(self, Self::Uncertain)
    }

    pub fn permanent(&self) -> bool {
        !matches!(
            self,
            Self::Network | Self::Server(_) | Self::RateLimited(_) | Self::Uncertain | Self::Busy
        )
    }
}

#[derive(Debug, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub id: u64,
    pub name: String,
    pub config: Secret,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runner {
    pub id: u64,
    pub name: String,
    pub online: bool,
    pub busy: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    pub id: u64,
    pub name: String,
}

#[derive(Deserialize)]
struct RunnerIdentity {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
struct Created {
    runner: RunnerIdentity,
    encoded_jit_config: Secret,
}

#[derive(Deserialize)]
struct RemoteRunner {
    id: u64,
    name: String,
    busy: bool,
    status: String,
}

impl RemoteRunner {
    fn checked(self) -> Result<Runner> {
        if self.id == 0 || !valid_name(&self.name) {
            return Err(Error::Malformed);
        }
        let online = match self.status.as_str() {
            "online" => true,
            "offline" => false,
            _ => return Err(Error::Malformed),
        };
        Ok(Runner {
            id: self.id,
            name: self.name,
            online,
            busy: self.busy,
        })
    }
}

#[derive(Deserialize)]
struct RemoteGroup {
    id: u64,
    name: String,
    visibility: String,
    allows_public_repositories: bool,
}

impl RemoteGroup {
    fn restricted(&self) -> bool {
        self.id > 0 && self.visibility == "selected" && !self.allows_public_repositories
    }
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
    private: bool,
    visibility: Option<String>,
}

impl Repository {
    fn is_private(&self) -> bool {
        self.private && self.visibility.as_deref().is_none_or(|v| v == "private")
    }
}

#[derive(Deserialize)]
struct Page<T> {
    total_count: usize,
    #[serde(
        alias = "repositories",
        alias = "runners",
        alias = "runner_groups",
        alias = "jobs"
    )]
    items: Vec<T>,
}

fn scope_path(scope: &Scope) -> String {
    match scope {
        Scope::Repository { owner, repo } => format!("/repos/{owner}/{repo}"),
        Scope::Organization { org, .. } => format!("/orgs/{org}"),
    }
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

// Never pass an invalid envelope to a worker. If GitHub has already assigned
// the runner ID, the host must reconcile that name before a replacement POST.
fn valid_config(encoded: &str) -> bool {
    // Same encoded limit as os/isolation/runfob-slot's registration reader.
    if encoded.is_empty() || encoded.len() > 96 * 1024 {
        return false;
    }
    let mut scratch = Zeroizing::new(vec![0; encoded.len()]);
    STANDARD.decode_slice(encoded, &mut scratch).is_ok()
}

/// Sanitize GitHub and hook-controlled display strings before reaching the console.
fn display(value: &str) -> String {
    runfob_core::display_text(value, 192)
}

/// Look up the GitHub App installation before a group has been chosen.
/// The group ID in an organization scope is ignored for this request.
pub fn discover_installation(scope: &Scope, client_id: &str, private_key: &Secret) -> Result<u64> {
    auth::discover(&http::agent(), scope, client_id, private_key)
}

/// Only offer groups configured for selected repositories with public access disabled.
/// [Client::check_access] additionally checks the actual repository selection.
pub fn list_groups(org: &str, credential: &Credential) -> Result<Vec<Group>> {
    let target = Scope::Organization {
        org: org.to_owned(),
        group_id: 1,
    };
    Client::new(&target, credential)?.groups()
}

pub struct Client {
    scope: Scope,
    auth: Auth,
    transport: Box<dyn Transport>,
    repos: Vec<String>,
}

impl Client {
    /// Validate local inputs without performing network I/O.
    pub fn new(scope: &Scope, credential: &Credential) -> Result<Self> {
        scope.validate().map_err(|_| Error::InvalidScope)?;
        credential
            .validate()
            .map_err(|_| Error::InvalidCredential)?;
        Ok(Self {
            scope: scope.clone(),
            auth: Auth::new(credential),
            transport: Box::new(http::agent()),
            repos: Vec::new(),
        })
    }

    fn get<T: DeserializeOwned>(&mut self, path: &str, history_repo: Option<&str>) -> Result<T> {
        let token = self
            .auth
            .token(&*self.transport, &self.scope, history_repo)?;
        request(&*self.transport, Method::GET, path, token, None)
    }

    // Ignore server-provided URLs. Refuse inconsistent or truncated selections
    // rather than approving a policy from only its first page.
    fn pages<T: DeserializeOwned>(
        &mut self,
        path: &str,
        history_repo: Option<&str>,
    ) -> Result<Vec<T>> {
        let delimiter = if path.contains('?') { '&' } else { '?' };
        let mut items = Vec::new();
        let mut total = None;
        loop {
            let page = items.len() / 100 + 1;
            let path = format!("{path}{delimiter}per_page=100&page={page}");
            let batch: Page<T> = self.get(&path, history_repo)?;
            if batch.total_count > 10_000
                || batch.items.len() > 100
                || total.is_some_and(|n| n != batch.total_count)
            {
                return Err(Error::Malformed);
            }
            total = Some(batch.total_count);
            let count = batch.items.len();
            items.extend(batch.items);
            if items.len() == batch.total_count {
                return Ok(items);
            }
            if items.len() > batch.total_count || count != 100 {
                return Err(Error::Malformed);
            }
        }
    }

    fn groups(&mut self) -> Result<Vec<Group>> {
        let path = format!("{}/actions/runner-groups", scope_path(&self.scope));
        let groups: Vec<RemoteGroup> = self.pages(&path, None)?;
        Ok(groups
            .into_iter()
            .filter(RemoteGroup::restricted)
            .map(|g| Group {
                id: g.id,
                name: display(&g.name),
            })
            .collect())
    }

    fn verify_target(&mut self) -> Result<()> {
        self.repos.clear();
        let path = scope_path(&self.scope);
        match self.scope.clone() {
            Scope::Repository { owner, repo } => {
                let info: Repository = self.get(&path, None)?;
                if !info.is_private()
                    || !info
                        .full_name
                        .eq_ignore_ascii_case(&format!("{owner}/{repo}"))
                {
                    return Err(Error::UnsafeTarget);
                }
                self.repos.push(info.full_name);
            }
            Scope::Organization { org, group_id } => {
                let group_path = format!("{path}/actions/runner-groups/{group_id}");
                let group: RemoteGroup = self.get(&group_path, None)?;
                if !group.restricted() || group.id != group_id {
                    return Err(Error::UnsafeTarget);
                }
                let selected: Vec<Repository> =
                    self.pages(&format!("{group_path}/repositories"), None)?;
                if selected.is_empty() {
                    return Err(Error::UnsafeTarget);
                }
                let mut verified = std::collections::BTreeSet::new();
                for item in selected {
                    let (owner, repo) =
                        item.full_name.split_once('/').ok_or(Error::UnsafeTarget)?;
                    let target = Scope::Repository {
                        owner: owner.to_owned(),
                        repo: repo.to_owned(),
                    };
                    if !item.is_private()
                        || !owner.eq_ignore_ascii_case(&org)
                        || target.validate().is_err()
                        || !verified.insert(item.full_name.to_ascii_lowercase())
                    {
                        return Err(Error::UnsafeTarget);
                    }
                }
                self.repos = verified.into_iter().collect();
            }
        }
        Ok(())
    }

    /// Check visibility and read access without changing the target. GitHub only
    /// conclusively proves a PAT's write access on the first registration.
    pub fn check_access(&mut self) -> Result<()> {
        self.verify_target()?;
        let path = format!("{}/actions/runners?per_page=1", scope_path(&self.scope));
        let _: Page<serde::de::IgnoredAny> = self.get(&path, None)?;
        Ok(())
    }

    /// Register one fresh runner. Never automatically repeat a mutating call.
    pub fn create(&mut self, name: &str, labels: &[String]) -> Result<Registration> {
        if !valid_name(name)
            || !(1..=100).contains(&labels.len())
            || labels.iter().any(|label| {
                label.trim().is_empty() || label.len() > 256 || label.chars().any(char::is_control)
            })
        {
            return Err(Error::InvalidInput);
        }
        self.verify_target()?;
        let group = match &self.scope {
            Scope::Repository { .. } => 1,
            Scope::Organization { group_id, .. } => *group_id,
        };
        let path = format!(
            "{}/actions/runners/generate-jitconfig",
            scope_path(&self.scope)
        );
        let token = self.auth.token(&*self.transport, &self.scope, None)?;
        let data =
            json!({"name":name, "labels":labels, "runner_group_id":group, "work_folder":"_work"});
        let created: Created = request(&*self.transport, Method::POST, &path, token, Some(data))
            .map_err(|err| match err {
                Error::Network | Error::Malformed | Error::Server(_) | Error::Rejected(409) => {
                    Error::Uncertain
                }
                other => other,
            })?;
        if created.runner.id == 0
            || created.runner.name != name
            || !valid_config(created.encoded_jit_config.expose())
        {
            return Err(Error::Uncertain);
        }
        Ok(Registration {
            id: created.runner.id,
            name: created.runner.name,
            config: created.encoded_jit_config,
        })
    }

    pub fn status(&mut self, id: u64) -> Result<Option<Runner>> {
        if id == 0 {
            return Err(Error::InvalidInput);
        }
        let path = format!("{}/actions/runners/{id}", scope_path(&self.scope));
        let remote: RemoteRunner = match self.get(&path, None) {
            Err(Error::NotFound) => return Ok(None),
            other => other?,
        };
        if remote.id != id {
            return Err(Error::IdentityMismatch);
        }
        remote.checked().map(Some)
    }

    /// Look for an exact name after an interrupted registration.
    pub fn find(&mut self, name: &str) -> Result<Option<Runner>> {
        if !valid_name(name) {
            return Err(Error::InvalidInput);
        }
        let path = format!("{}/actions/runners?name={name}", scope_path(&self.scope));
        let mut results: Vec<RemoteRunner> = self.pages(&path, None)?;
        match results.pop() {
            None => Ok(None),
            Some(remote) if results.is_empty() && remote.name == name => remote.checked().map(Some),
            _ => Err(Error::IdentityMismatch),
        }
    }

    /// Recheck the session-owned ID and exact name immediately before deletion.
    /// The GitHub REST API has no atomic check-and-delete operation.
    pub fn remove_idle(&mut self, id: u64, name: &str) -> Result<()> {
        let Some(remote) = self.status(id)? else {
            return Ok(());
        };
        if remote.name != name {
            return Err(Error::IdentityMismatch);
        }
        if remote.busy {
            return Err(Error::Busy);
        }
        let path = format!("{}/actions/runners/{id}", scope_path(&self.scope));
        let token = self.auth.token(&*self.transport, &self.scope, None)?;
        match request(&*self.transport, Method::DELETE, &path, token, None) {
            Err(Error::NotFound) => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests;
