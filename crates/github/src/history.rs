//! Optional, read-only enrichment. Hook data supplies a hint, never a URL or
//! authority to read another repository. Each ephemeral runner gets one job.
use crate::{Client, Error, Result, display, http::timestamp, valid_name};
use runfob_core::{Job, Outcome, Scope, Step};
use serde::Deserialize;

#[derive(Debug, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobReport {
    pub job: Job,
    pub outcome: Outcome,
    pub steps: Vec<Step>,
    pub completed: bool,
}

#[derive(Deserialize)]
struct RemoteJob {
    id: u64,
    run_id: u64,
    run_attempt: Option<u32>,
    runner_id: Option<u64>,
    runner_name: Option<String>,
    name: String,
    workflow_name: Option<String>,
    head_branch: Option<String>,
    head_sha: Option<String>,
    status: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    steps: Option<Vec<RemoteStep>>,
}

#[derive(Deserialize)]
struct RemoteStep {
    name: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
}

fn outcome(value: Option<&str>) -> Outcome {
    match value {
        Some("success") => Outcome::Passed,
        Some("failure" | "timed_out" | "startup_failure") => Outcome::Failed,
        Some("cancelled" | "canceled") => Outcome::Canceled,
        Some("skipped") => Outcome::Skipped,
        _ => Outcome::Unknown,
    }
}

fn seconds(start: Option<i64>, end: Option<i64>) -> u32 {
    start
        .zip(end)
        .and_then(|(a, b)| u32::try_from(b - a).ok())
        .unwrap_or_default()
}

impl RemoteJob {
    fn report(self, hint: &Job) -> JobReport {
        let start = self.started_at.as_deref().and_then(timestamp);
        let completed = self.status == "completed";
        let job = Job {
            repo: hint.repo.clone(),
            run_id: self.run_id,
            attempt: hint.attempt,
            job_id: self.id,
            name: display(&self.name),
            workflow: display(self.workflow_name.as_deref().unwrap_or(&hint.workflow)),
            git_ref: display(self.head_branch.as_deref().unwrap_or(&hint.git_ref)),
            commit: display(self.head_sha.as_deref().unwrap_or(&hint.commit)),
        };
        let steps = self
            .steps
            .unwrap_or_default()
            .into_iter()
            .take(runfob_core::MAX_STEPS)
            .map(|step| {
                let at = step.started_at.as_deref().and_then(timestamp);
                Step {
                    name: display(&step.name),
                    start_secs: seconds(start, at),
                    duration_secs: seconds(at, step.completed_at.as_deref().and_then(timestamp)),
                    outcome: outcome(step.conclusion.as_deref()),
                }
            })
            .collect();
        JobReport {
            job,
            outcome: if completed {
                outcome(self.conclusion.as_deref())
            } else {
                Outcome::Unknown
            },
            steps,
            completed,
        }
    }
}

impl Client {
    /// Resolve a matrix job within its specific run attempt. A missing optional
    /// Actions read grant or a not-yet-assigned job leaves local history intact.
    pub fn job(
        &mut self,
        hint: &Job,
        runner_id: u64,
        runner_name: &str,
    ) -> Result<Option<JobReport>> {
        let (owner, repo) = hint.repo.split_once('/').ok_or(Error::InvalidInput)?;
        let target = Scope::Repository {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        };
        target.validate().map_err(|_| Error::InvalidInput)?;
        if hint.run_id == 0 || hint.attempt == 0 || runner_id == 0 || !valid_name(runner_name) {
            return Err(Error::InvalidInput);
        }
        if self.repos.is_empty() {
            self.verify_target()?;
        }
        if !self
            .repos
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&hint.repo))
        {
            return Err(Error::InvalidScope);
        }
        let path = format!(
            "/repos/{owner}/{repo}/actions/runs/{}/attempts/{}/jobs",
            hint.run_id, hint.attempt
        );
        let jobs: Vec<RemoteJob> = match self.pages(&path, Some(repo)) {
            Err(Error::NotFound | Error::Forbidden | Error::Rejected(422)) => return Ok(None),
            other => other?,
        };
        let mut matches = jobs.into_iter().filter(|j| {
            j.runner_id == Some(runner_id) && j.runner_name.as_deref() == Some(runner_name)
        });
        let Some(job) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some()
            || job.id == 0
            || job.run_id != hint.run_id
            || job
                .run_attempt
                .is_some_and(|attempt| attempt != hint.attempt)
            || (hint.job_id != 0 && job.id != hint.job_id)
        {
            return Err(Error::IdentityMismatch);
        }
        Ok(Some(job.report(hint)))
    }
}
