//! The elevated process never opens a path supplied by its caller. The wire
//! format contains a signed release, selection, opaque target identity, the
//! encrypted vault and a bounded stream of the required release components.
use crate::{Device, confirm, exclusions, validate_device};
use anyhow::{Context, Result, ensure};
use runfob_core::{Delivery, TOOLS};
use runfob_media::{Image, minimum_bytes};
use runfob_release::{Component, Release};
use runfob_vault::{VAULT_BYTES, check_image};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
};
use tempfile::TempDir;
use uuid::Uuid;

const MAX_FRAME: usize = 256 * 1024;
pub(super) type Verify = fn(&[u8], &[u8]) -> Result<Release>;
pub(super) type Discover = fn(&[PathBuf]) -> Result<Vec<Device>>;
pub(super) type Writer<'a> = dyn FnMut(&mut File) -> Result<()> + 'a;
type Acquire<'a> = dyn FnMut(&Device, &[PathBuf], &mut Writer<'_>) -> Result<()> + 'a;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    device: Device,
    confirmation: String,
    manifest: String,
    signature: String,
    vault_digest: [u8; 32],
    tools: Vec<String>,
    delivery: Delivery,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Reply {
    Accepted,
    Failed(Failure),
    Ready([u8; 16]),
    Progress {
        phase: String,
        done: u64,
        total: u64,
    },
    Complete,
}

// A clean child exit is insufficient. Every phase must start at zero and end
// at its full length, with identical byte counts for writing and read-back.
const PHASES: [&str; 3] = ["Checking files", "Writing", "Verifying"];

#[derive(Default)]
struct Progress {
    phase: usize,
    done: u64,
    total: u64,
}

impl Progress {
    fn advance(&mut self, phase: &str, done: u64, total: u64) -> Result<()> {
        ensure!(
            PHASES.get(self.phase) == Some(&phase) && total > 0 && done <= total,
            "unexpected USB writer phase"
        );
        if self.done == self.total {
            ensure!(
                done == 0 && (self.phase != 2 || total == self.total),
                "inconsistent USB verification length"
            );
        } else {
            ensure!(
                done > self.done && total == self.total,
                "invalid USB writer progress"
            );
        }
        self.done = done;
        self.total = total;
        if done == total {
            self.phase += 1;
        }
        Ok(())
    }
}

// Never relay operating-system diagnostics or privileged filesystem names
// over IPC. The caller receives a fixed set of actionable failure reasons.
#[derive(Clone, Copy, Serialize, Deserialize)]
enum Failure {
    Request,
    Staging,
    Changed,
    Consent,
    Busy,
    Transfer,
    Eject,
    Cleanup,
}

fn reply(input: &mut dyn Read) -> Result<Reply> {
    Ok(match receive(input)? {
        Reply::Failed(reason) => anyhow::bail!(match reason {
            Failure::Request => "the writer rejected the release or drive confirmation",
            Failure::Staging =>
                "could not stage and verify the release. Check free space and the downloaded files",
            Failure::Changed =>
                "USB identity, volumes or eligibility changed. Select the drive again",
            Failure::Consent => "the USB operation was cancelled before writing",
            Failure::Busy =>
                "could not claim the USB drive. Close files on it and check permissions",
            Failure::Transfer => "the writer could not finish and verify this USB drive",
            Failure::Eject => "USB verified. Eject it through your operating system before removal",
            Failure::Cleanup => "USB verified and ejected. Temporary file cleanup failed",
        }),
        response => response,
    })
}

fn send(output: &mut dyn Write, frame: &impl Serialize) -> Result<()> {
    let encoded = serde_json::to_vec(frame)?;
    ensure!(encoded.len() <= MAX_FRAME, "oversized helper message");
    output.write_all(&(encoded.len() as u32).to_le_bytes())?;
    output.write_all(&encoded)?;
    output.flush()?;
    Ok(())
}

fn receive<T: DeserializeOwned>(input: &mut dyn Read) -> Result<T> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    ensure!(
        (1..=MAX_FRAME).contains(&len),
        "invalid helper message size"
    );
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

impl Request {
    fn check(&self, verify: Verify) -> Result<Release> {
        ensure!(self.version == 1, "unsupported writer protocol");
        validate_device(&self.device)?;
        ensure!(
            self.confirmation == self.device.confirmation(),
            "wrong USB confirmation"
        );
        let release = verify(
            &hex::decode(&self.manifest)?,
            &hex::decode(&self.signature)?,
        )?;
        let needed = minimum_bytes(&release, &self.tools, self.delivery)?;
        ensure!(
            self.device.bytes >= needed && self.device.bytes <= i64::MAX as u64,
            "unsupported USB capacity. At least {needed} bytes required"
        );
        Ok(release)
    }

    fn files<'a>(&self, release: &'a Release) -> Result<Vec<&'a Component>> {
        let mut files = vec![release.component("efi")?, release.component("host")?];
        if self.delivery == Delivery::Preload {
            files.push(release.component("worker")?);
            for id in TOOLS {
                if self.tools.iter().any(|tool| tool == id) {
                    files.push(release.component(id)?);
                }
            }
        }
        Ok(files)
    }

    fn recheck(&self, exclude: &[PathBuf], discover: Discover) -> Result<()> {
        confirm(&self.device, &self.confirmation, &discover(exclude)?)
    }
}

/// Keep the verified handles open until the helper finishes. No rereading of
/// caller-controlled paths between local verification and transfer.
pub(super) struct Prepared<'a> {
    request: Request,
    vault: &'a [u8],
    files: Vec<(File, u64)>,
    exclude: Vec<PathBuf>,
}

impl<'a> Prepared<'a> {
    pub(super) fn new(
        device: &Device,
        confirmed: &str,
        image: &Image<'a>,
        progress: &mut dyn FnMut(&str, u64, u64),
        verify: Verify,
        discover: Discover,
    ) -> Result<Self> {
        check_image(image.vault)?;
        let request = Request {
            version: 1,
            device: device.clone(),
            confirmation: confirmed.to_owned(),
            manifest: hex::encode(&image.release.json),
            signature: hex::encode(&image.release.signature),
            vault_digest: Sha256::digest(image.vault).into(),
            tools: image.tools.to_vec(),
            delivery: image.delivery,
        };
        let release = request.check(verify)?;
        let components = request.files(&release)?;
        let total = components.iter().map(|f| f.bytes).sum();
        let mut done = 0;
        let mut files = Vec::new();
        let mut exclude = exclusions()?;
        exclude.push(image.dir.canonicalize()?);
        for item in components {
            let path = image.dir.join(&item.filename);
            let source = release.open_verified(&item.id, &path, |n| {
                progress("Checking files", done + n, total);
            })?;
            done += item.bytes;
            exclude.push(path.canonicalize()?);
            #[cfg(target_os = "linux")]
            {
                use std::os::fd::AsRawFd;
                // Also protect the original filesystem if a path is replaced.
                exclude.push(format!("/proc/self/fd/{}", source.as_raw_fd()).into());
            }
            files.push((source, item.bytes));
        }
        request.recheck(&exclude, discover)?;
        Ok(Self {
            request,
            vault: image.vault,
            files,
            exclude,
        })
    }

    pub(super) fn exchange(
        &mut self,
        output: &mut dyn Write,
        input: &mut dyn Read,
        progress: &mut dyn FnMut(&str, u64, u64),
        discover: Discover,
    ) -> Result<()> {
        send(output, &self.request)?;
        ensure!(
            matches!(reply(input)?, Reply::Accepted),
            "unexpected USB writer handshake"
        );
        let total = self.files.iter().map(|f| f.1).sum::<u64>() + VAULT_BYTES;
        let mut done = VAULT_BYTES;
        output.write_all(self.vault)?;
        let mut buffer = vec![0; 1024 * 1024];
        for (file, bytes) in &mut self.files {
            let mut left = *bytes;
            while left > 0 {
                let part = &mut buffer[..left.min(1024 * 1024) as usize];
                file.read_exact(part)?;
                output.write_all(part)?;
                done += part.len() as u64;
                progress("Staging", done, total);
                left -= part.len() as u64;
            }
        }
        output.flush()?;
        let Reply::Ready(challenge) = reply(input)? else {
            anyhow::bail!("unexpected USB writer handshake");
        };
        self.request.recheck(&self.exclude, discover)?;
        // A stale request, a replayed file or a caller that exited mid-transfer
        // cannot commit. The helper chooses this nonce only after full staging.
        send(output, &challenge)?;
        let mut state = Progress::default();
        loop {
            match reply(input)? {
                Reply::Progress { phase, done, total } => {
                    state.advance(&phase, done, total)?;
                    progress(&phase, done, total);
                }
                Reply::Complete if state.phase == PHASES.len() => return Ok(()),
                _ => anyhow::bail!("unexpected USB writer response"),
            }
        }
    }
}

pub(super) fn serve(
    input: &mut dyn Read,
    output: &mut dyn Write,
    staging: &mut dyn FnMut() -> Result<TempDir>,
    verify: Verify,
    discover: Discover,
    acquire: &mut Acquire<'_>,
) -> Result<()> {
    let mut failure = Failure::Request;
    let result = (|| {
        let request: Request = receive(input)?;
        let release = request.check(verify)?;
        failure = Failure::Staging;
        let dir = staging()?;
        let mut exclude = exclusions()?;
        exclude.push(dir.path().canonicalize()?);
        failure = Failure::Changed;
        request.recheck(&exclude, discover)?;
        send(output, &Reply::Accepted)?;
        failure = Failure::Staging;
        let mut vault = vec![0; VAULT_BYTES as usize];
        input.read_exact(&mut vault)?;
        ensure!(
            <[u8; 32]>::from(Sha256::digest(&vault)) == request.vault_digest,
            "encrypted vault changed during transfer"
        );
        check_image(&vault)?;
        for item in request.files(&release)? {
            // Only a fixed filename from the reverified manifest, in our own
            // private directory. No archive extraction, traversal or overwriting.
            let mut staged = File::create_new(dir.path().join(&item.filename))?;
            item.copy_verified(&mut *input, &mut staged, |_| {})?;
            staged.flush()?;
        }
        let challenge = *Uuid::new_v4().as_bytes();
        send(output, &Reply::Ready(challenge))?;
        failure = Failure::Consent;
        let answer: [u8; 16] = receive(input).context("USB operation cancelled")?;
        ensure!(answer == challenge, "USB operation was not confirmed");
        failure = Failure::Changed;
        request.recheck(&exclude, discover)?;
        let image = Image {
            release: &release,
            dir: dir.path(),
            vault: &vault,
            tools: &request.tools,
            delivery: request.delivery,
        };
        failure = Failure::Busy;
        acquire(&request.device, &exclude, &mut |target| {
            failure = Failure::Transfer;
            image.write_checked(target, request.device.bytes, |phase, done, total| {
                send(
                    output,
                    &Reply::Progress {
                        phase: phase.to_owned(),
                        done,
                        total,
                    },
                )
                .context("setup disconnected. Drive may be incomplete")
            })?;
            failure = Failure::Eject;
            Ok(())
        })?;
        failure = Failure::Cleanup;
        dir.close()?;
        send(output, &Reply::Complete)
    })();
    if result.is_err() {
        let _ = send(output, &Reply::Failed(failure));
    }
    result
}

#[cfg(test)]
mod tests;
