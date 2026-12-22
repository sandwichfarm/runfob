//! One event loop owns every slot. Only the I/O adapters can talk to the
//! network or start processes. Replies arrive asynchronously through the loop.
use crate::history::{Phase, Reading, Recorder, enrich};
use runfob_core::{Control, MAX_RUNS, Secret, Snapshot, System, Worker, WorkerState};
use runfob_github::{Error, JobReport, Registration, Result as GitHubResult, Runner};
use runfob_telemetry::{can_admit, capacity};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug)]
pub(crate) enum Action {
    Prepare(u8),
    Launch(u8, Secret),
    Cleanup(u8),
    Poll(Vec<u8>),
    Api(Request),
}

#[derive(Debug)]
pub(crate) enum Request {
    Register(u8, String, Vec<String>),
    Inspect(u8, u64),
    Find(u8, String),
    Retire(u8, u64, String),
    Report(u64, String, runfob_core::Job),
}

#[derive(Debug)]
pub(crate) enum Event {
    Prepared(u8, bool),
    Launched(u8, bool),
    Cleaned(u8, bool),
    Polled(Vec<u8>, BTreeMap<u8, Reading>),
    Api(Reply),
}

#[derive(Debug)]
pub(crate) enum Reply {
    Registered(u8, GitHubResult<Registration>),
    Inspected(u8, GitHubResult<Option<Runner>>),
    Found(u8, GitHubResult<Option<Runner>>),
    Retired(u8, GitHubResult<()>),
    Report(u64, GitHubResult<Option<JobReport>>),
}

#[derive(Debug, PartialEq, Eq)]
enum Stage {
    Preparing,
    Register,
    Pending,
    Watching,
    Find,
    Retire,
    Cleanup,
    Quarantined,
    Done,
}

struct Lease {
    worker: Worker,
    stage: Stage,
    recorder: Recorder,
    launched: u64,
    api_due: u64,
    poll_failures: u8,
    online: bool,
    inspected: bool,
    remote_busy: bool,
    cleaned: bool,
    uncertain: bool,
    pending_post: bool,
    draining: bool,
}

impl Lease {
    fn new(slot: u8, name: String) -> Self {
        Self {
            worker: Worker {
                slot,
                runner_name: name,
                state: WorkerState::Preparing,
                ..Worker::default()
            },
            stage: Stage::Preparing,
            recorder: Recorder::default(),
            launched: 0,
            api_due: 0,
            poll_failures: 0,
            online: false,
            inspected: false,
            remote_busy: false,
            cleaned: false,
            uncertain: false,
            pending_post: false,
            draining: false,
        }
    }

    fn cleanup(&mut self) {
        self.stage = Stage::Cleanup;
        self.worker.state = WorkerState::Cleaning;
    }

    fn quarantine(&mut self, reason: &str) {
        self.stage = Stage::Quarantined;
        self.worker.state = WorkerState::Blocked;
        self.worker.note = reason.to_string();
    }
}

struct PendingReport {
    id: u64,
    name: String,
    count: u8,
    due: u64,
}

#[derive(Default)]
pub(crate) struct Fleet {
    pub view: Snapshot,
    slots: BTreeMap<u8, Lease>,
    initial_limit: Option<String>,
    ready: bool,
    connected: bool,
    pub forced: bool,
    pub retry: bool,
    pub notices: VecDeque<String>,
    sequence: u32,
    next_start: u64,
    rate_until: u64,
    blocked: bool,
    failures: u32,
    next_poll: u64,
    polling: bool,
    api_busy: bool,
    reports: VecDeque<PendingReport>,
}

impl Fleet {
    pub fn new(view: Snapshot) -> Self {
        Self {
            view,
            ..Self::default()
        }
    }

    pub fn mounted(&mut self) {
        self.ready = true;
        self.view.message.clear();
    }

    pub fn measure(&mut self, system: System) {
        self.connected = !system.address.is_empty() && !system.gateway.is_empty();
        self.view.system = system;
        if self.ready && self.initial_limit.is_none() {
            let auto = capacity(&self.view.system, 0);
            self.view.auto_capacity = auto.workers;
            self.initial_limit = Some(auto.reason);
        }
        self.limit();
    }

    pub fn disconnected(&mut self) {
        self.connected = false;
        self.view.online = false;
    }

    fn limit(&mut self) {
        let operator = self.view.settings.workers;
        let ceiling = self.view.auto_capacity;
        self.view.capacity = if operator == 0 {
            ceiling
        } else {
            operator.min(ceiling)
        };
        self.view.limit_reason = if self.view.system.memory_pressure {
            "memory pressure".into()
        } else if self.view.capacity < ceiling {
            "worker limit".into()
        } else {
            self.initial_limit
                .clone()
                .unwrap_or_else(|| "checking host".into())
        };
    }

    pub fn control(&mut self, command: Control) {
        match command {
            Control::Status | Control::Save => {}
            Control::Shutdown { force } => {
                self.view.stopping = true;
                self.forced |= force;
            }
            _ if self.view.stopping => {}
            Control::Pause { paused } => self.view.paused = paused,
            Control::Apply { settings } => {
                if settings.validate().is_ok() {
                    self.view.settings = settings;
                    self.limit();
                    self.view.message = "Settings applied for this session".into();
                } else {
                    self.view.message = "Choose a worker limit from 1 to 16 or automatic".into();
                }
            }
            Control::Retry => {
                self.retry = true;
                self.next_start = 0;
                self.blocked = false;
                self.failures = 0;
                self.view.message = "Checking the connection…".into();
                if self.slots.is_empty() {
                    self.initial_limit = None;
                }
                for lease in self
                    .slots
                    .values_mut()
                    .filter(|s| s.stage == Stage::Quarantined)
                {
                    lease.api_due = 0;
                    lease.stage = if !lease.cleaned {
                        Stage::Cleanup
                    } else if lease.uncertain {
                        Stage::Find
                    } else {
                        Stage::Retire
                    };
                }
            }
        }
    }

    pub fn empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut v = self.view.clone();
        v.workers = self.slots.values().map(|l| l.worker.clone()).collect();
        v
    }

    /// Check fairness and outstanding reservations before authorizing one more worker.
    fn admit(&mut self, now: u64) -> Option<Action> {
        if !self.ready
            || !self.connected
            || self.view.paused
            || self.view.stopping
            || self.blocked
            || self.next_start.max(self.rate_until) > now
            || self.slots.len() >= usize::from(self.view.capacity)
            || self.slots.values().any(|l| {
                l.pending_post
                    || l.uncertain
                    || matches!(l.stage, Stage::Preparing | Stage::Register)
            })
        {
            return None;
        }
        let workers: Vec<_> = self.slots.values().map(|l| l.worker.clone()).collect();
        if !can_admit(&self.view.system, &workers) {
            return None;
        }
        let slot = (1..=self.view.capacity).find(|n| !self.slots.contains_key(n))?;
        self.sequence = self.sequence.checked_add(1)?;
        let name = format!("runfob-{}-{slot}-{}", self.view.boot_id, self.sequence);
        self.slots.insert(slot, Lease::new(slot, name));
        self.next_start = now + 2000;
        Some(Action::Prepare(slot))
    }

    fn draining(&self, slot: u8) -> bool {
        self.view.paused || self.view.stopping || slot > self.view.capacity
    }

    // Preparation can span several host samples. Check the current headroom
    // again before requesting a registration and before delivering it.
    fn room_for(&self, slot: u8) -> bool {
        let others: Vec<_> = self
            .slots
            .iter()
            .filter(|(id, _)| **id != slot)
            .map(|(_, lease)| lease.worker.clone())
            .collect();
        can_admit(&self.view.system, &others)
    }

    fn queue_report(&mut self, report: PendingReport) {
        // A later job can finish while an earlier job is waiting for GitHub
        // to expose its steps. A delayed retry must not block a fresh report.
        let index = self
            .reports
            .partition_point(|other| other.due <= report.due);
        self.reports.insert(index, report);
    }

    /// Emit independent local operations, with at most one GitHub call and
    /// one batched statistics read outstanding. All time inputs are monotonic ms.
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        self.slots.retain(|_, s| s.stage != Stage::Done);
        let mut actions = vec![];
        let mut poll = vec![];
        let mut api = None;
        let available = self.connected && !self.api_busy && self.rate_until <= now;
        // Admission serializes preparation and registration, so at most one
        // reserved slot can be ready to register here.
        let no_room = self.slots.iter().find_map(|(&id, lease)| {
            (lease.stage == Stage::Register && !self.room_for(id)).then_some(id)
        });
        for (&slot, s) in &mut self.slots {
            let drain = self.view.paused || self.view.stopping || slot > self.view.capacity;
            if self.forced
                && matches!(
                    s.stage,
                    Stage::Watching | Stage::Register | Stage::Quarantined
                )
            {
                if s.cleaned {
                    s.stage = Stage::Done;
                } else {
                    s.cleanup();
                }
            } else if s.stage == Stage::Register
                && (drain || !self.connected || self.blocked || no_room == Some(slot))
            {
                s.cleanup();
            }
            if s.stage == Stage::Watching {
                if drain {
                    if !s.draining && !s.recorder.busy() && !s.remote_busy {
                        s.api_due = 0;
                    }
                    s.worker.state = WorkerState::Draining;
                }
                s.draining = drain;
            }
            if s.stage == Stage::Cleanup {
                s.stage = Stage::Pending;
                actions.push(Action::Cleanup(slot));
                continue;
            }
            if s.stage == Stage::Watching && !self.polling && self.next_poll <= now {
                poll.push(slot);
            }
            if api.is_some() || !available || s.api_due > now {
                continue;
            }
            let name = &s.worker.runner_name;
            let id = s.worker.runner_id;
            api = match s.stage {
                Stage::Register => {
                    s.pending_post = true;
                    s.worker.state = WorkerState::Registering;
                    Some(Request::Register(
                        slot,
                        name.clone(),
                        self.view.labels.clone(),
                    ))
                }
                Stage::Find => Some(Request::Find(slot, name.clone())),
                Stage::Retire => Some(Request::Retire(slot, id, name.clone())),
                Stage::Watching if !self.polling && !poll.contains(&slot) => {
                    if drain && !s.recorder.busy() && !s.remote_busy {
                        Some(Request::Retire(slot, id, name.clone()))
                    } else {
                        Some(Request::Inspect(slot, id))
                    }
                }
                _ => None,
            };
            // Read-only inspections can run alongside sampling. An inspection
            // arriving after the listener exited must not resurrect the slot.
            if api.is_some() && !matches!(api, Some(Request::Inspect(..))) {
                s.stage = Stage::Pending;
            }
        }
        if !poll.is_empty() {
            self.polling = true;
            self.next_poll = now + 2000;
            actions.push(Action::Poll(poll));
        }
        if available && api.is_none() && !self.view.stopping {
            while let Some(p) = self.reports.front() {
                if p.due > now {
                    break;
                }
                if let Some(run) = self
                    .view
                    .runs
                    .iter()
                    .find(|r| r.id == p.id && r.boot_id == self.view.boot_id)
                {
                    api = Some(Request::Report(p.id, p.name.clone(), run.job.clone()));
                    break;
                }
                self.reports.pop_front();
            }
        }
        if let Some(request) = api {
            self.api_busy = true;
            actions.push(Action::Api(request));
        }
        if let Some(prepare) = self.admit(now) {
            actions.push(prepare);
        }
        actions
    }

    fn backoff(&mut self, now: u64, reason: String) {
        self.failures = (self.failures + 1).min(7);
        self.next_start = now + ((1_u64 << self.failures) * 1000).min(120_000);
        self.view.message = reason;
    }

    fn problem(&mut self, now: u64, error: &Error) {
        if let Some(delay) = error.cooldown() {
            self.rate_until = self
                .rate_until
                .max(now.saturating_add(delay.as_millis().min(u128::from(u64::MAX)) as u64));
        }
        self.view.online = false;
        self.blocked |= error.permanent();
        self.backoff(now, error.to_string());
    }

    fn observe(&mut self, slot: u8, reading: Option<Reading>, now: u64, wall: u64) {
        let drain = self.draining(slot);
        let Some(s) = self
            .slots
            .get_mut(&slot)
            .filter(|s| s.stage == Stage::Watching)
        else {
            return;
        };
        let Some(reading) = reading else {
            s.poll_failures = s.poll_failures.saturating_add(1);
            if s.poll_failures >= 3 {
                s.worker.state = WorkerState::Blocked;
                s.worker.note = "Waiting for worker status".into();
                self.next_start = now + 5000;
            }
            return;
        };
        s.poll_failures = 0;
        s.worker.note.clear();
        let phase = reading.state;
        let was_busy = s.recorder.busy();
        s.recorder.record(&mut s.worker, reading, now, wall);
        if !was_busy && s.recorder.busy() {
            self.notices.push_back(format!("slot {slot} busy"));
        }
        if matches!(phase, Phase::Finished | Phase::Failed) {
            let failed = phase == Phase::Failed && !s.recorder.busy();
            s.cleanup();
            if failed {
                self.backoff(now, "The listener stopped before a job arrived".into());
            }
            return;
        }
        if !s.recorder.busy()
            && !s.remote_busy
            && !s.online
            && now.saturating_sub(s.launched) > 180_000
            && self.connected
        {
            s.cleanup();
            self.backoff(now, "The listener did not connect in time".into());
            return;
        }
        s.worker.state = if drain {
            WorkerState::Draining
        } else if s.recorder.busy() || s.remote_busy {
            WorkerState::Running
        } else if phase == Phase::Listening && s.online {
            WorkerState::Idle
        } else {
            WorkerState::Registering
        };
    }

    pub fn event(&mut self, event: Event, now: u64, wall: u64) -> Option<Action> {
        match event {
            Event::Api(reply) => {
                self.api_busy = false;
                return self.reply(reply, now);
            }
            Event::Polled(slots, mut readings) => {
                self.polling = false;
                self.next_poll = self.next_poll.max(now + 100);
                for slot in slots {
                    self.observe(slot, readings.remove(&slot), now, wall);
                }
            }
            Event::Prepared(slot, ok) => {
                let s = self.slots.get_mut(&slot)?;
                if ok {
                    s.stage = Stage::Register;
                } else {
                    s.cleanup();
                    self.backoff(
                        now,
                        "Worker isolation or network check failed. Retrying…".into(),
                    );
                }
            }
            Event::Launched(slot, ok) => {
                let s = self.slots.get_mut(&slot)?;
                if ok {
                    s.stage = Stage::Watching;
                    s.launched = now;
                } else {
                    s.cleanup();
                    self.backoff(now, "Could not start the GitHub listener".into());
                }
            }
            Event::Cleaned(slot, ok) => {
                let s = self.slots.get_mut(&slot)?;
                if !ok {
                    s.quarantine("Cleanup failed. Retry before using this slot");
                    return None;
                }
                self.notices.push_back(format!("slot {slot} cleaned"));
                s.cleaned = true;
                s.api_due = 0;
                s.stage = if self.forced {
                    Stage::Done
                } else if s.uncertain {
                    Stage::Find
                } else if s.worker.runner_id != 0 {
                    Stage::Retire
                } else {
                    Stage::Done
                };
                if let Some(run) = std::mem::take(&mut s.recorder).finish(&self.view.boot_id) {
                    if run.job.run_id != 0 && !run.job.repo.is_empty() {
                        let name = s.worker.runner_name.clone();
                        self.queue_report(PendingReport {
                            id: run.id,
                            name,
                            count: 0,
                            due: now,
                        });
                    }
                    self.view.runs.insert(0, run);
                    self.view.runs.truncate(MAX_RUNS);
                }
            }
        }
        None
    }

    fn reply(&mut self, reply: Reply, now: u64) -> Option<Action> {
        match reply {
            Reply::Registered(slot, result) => {
                let drain = self.draining(slot) || !self.connected || !self.room_for(slot);
                let s = self.slots.get_mut(&slot)?;
                s.pending_post = false;
                match result {
                    Ok(reg) if reg.id > 0 && reg.name == s.worker.runner_name => {
                        s.worker.runner_id = reg.id;
                        if drain {
                            s.cleanup();
                        } else {
                            return Some(Action::Launch(slot, reg.config));
                        }
                    }
                    result => {
                        let err = result.err().unwrap_or(Error::Uncertain);
                        s.uncertain = err.uncertain();
                        s.cleanup();
                        self.problem(now, &err);
                    }
                }
            }
            Reply::Inspected(slot, result) => {
                let s = self
                    .slots
                    .get_mut(&slot)
                    .filter(|s| s.stage == Stage::Watching)?;
                s.api_due = now + if s.online { 60_000 } else { 10_000 };
                match result {
                    Ok(Some(remote))
                        if remote.id == s.worker.runner_id
                            && remote.name == s.worker.runner_name =>
                    {
                        if !s.online && remote.online {
                            self.notices.push_back(format!("slot {slot} listening"));
                            self.failures = 0;
                            self.view.message.clear();
                        }
                        s.online = remote.online;
                        s.remote_busy = remote.busy;
                        self.view.online = true;
                    }
                    Ok(Some(_)) => {
                        s.cleanup();
                        self.problem(now, &Error::IdentityMismatch);
                    }
                    Ok(None) => {
                        // JIT entries disappear as GitHub finishes the job. Let the
                        // listener exit and the hook publish its final metadata.
                        s.online = false;
                        s.remote_busy = false;
                        if !s.recorder.busy() && now.saturating_sub(s.launched) > 120_000 {
                            s.cleanup();
                            self.backoff(now, "GitHub retired this registration".into());
                        }
                    }
                    Err(e) => {
                        s.online = false;
                        self.problem(now, &e);
                    }
                }
            }
            Reply::Found(slot, result) => {
                let s = self.slots.get_mut(&slot)?;
                match result {
                    Ok(Some(remote))
                        if remote.name == s.worker.runner_name
                            && !remote.online
                            && !remote.busy =>
                    {
                        s.uncertain = false;
                        s.worker.runner_id = remote.id;
                        s.stage = Stage::Retire;
                    }
                    Ok(Some(_)) => {
                        s.quarantine("Registration is in use. Check GitHub before retrying")
                    }
                    Ok(None) => {
                        // Check twice, separated in time, before issuing another POST.
                        if s.inspected {
                            s.stage = Stage::Done;
                        } else {
                            s.inspected = true;
                            s.api_due = now + 15_000;
                            s.stage = Stage::Find;
                        }
                    }
                    Err(e) => {
                        if e.permanent() {
                            s.quarantine("Registration unknown. Check GitHub and retry");
                        } else {
                            s.stage = Stage::Find;
                            s.api_due = now + 30_000;
                        }
                        self.problem(now, &e);
                    }
                }
            }
            Reply::Retired(slot, result) => {
                let s = self.slots.get_mut(&slot)?;
                match result {
                    Ok(()) => {
                        if s.cleaned {
                            s.stage = Stage::Done;
                        } else {
                            s.worker.runner_id = 0;
                            s.cleanup();
                        }
                    }
                    Err(Error::Busy) if !s.cleaned => {
                        s.remote_busy = true;
                        s.api_due = now + 5000;
                        s.stage = Stage::Watching;
                    }
                    Err(e) => {
                        s.api_due = now + 30_000;
                        if !s.cleaned {
                            s.stage = Stage::Watching;
                        } else if e.permanent() {
                            s.quarantine("Could not reconcile this runner. Check GitHub");
                        } else {
                            s.stage = Stage::Retire;
                        }
                        self.problem(now, &e);
                    }
                }
            }
            Reply::Report(id, result) => {
                let at = self.reports.iter().position(|report| report.id == id)?;
                let mut pending = self.reports.remove(at)?;
                let retry = match result {
                    Ok(Some(report)) => {
                        let pending = !report.completed;
                        if let Some(run) = self
                            .view
                            .runs
                            .iter_mut()
                            .find(|r| r.id == id && r.boot_id == self.view.boot_id)
                        {
                            enrich(run, report);
                        }
                        pending
                    }
                    Ok(None) => true,
                    Err(e) => {
                        // Reading job history is an optional permission.
                        if e.cooldown().is_some() {
                            self.problem(now, &e);
                        }
                        !e.permanent()
                    }
                };
                if retry && pending.count < 3 {
                    pending.count += 1;
                    pending.due = now + 5000 * u64::from(pending.count);
                    self.queue_report(pending);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
