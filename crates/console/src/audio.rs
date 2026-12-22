//! Short generated, quiet cues. The playback worker is optional. Missing audio
//! hardware, a stuck driver or a full queue cannot block the operator.
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

const PLAYER: &str = "/usr/bin/aplay";

fn samples(high: bool) -> Vec<u8> {
    let base = if high { 740.0 } else { 540.0 };
    let mut pcm = Vec::with_capacity(2 * 960);
    for i in 0..960 {
        let t = f64::from(i) / 12_000.0;
        let phase = std::f64::consts::TAU * (base * t + 625.0 * t * t);
        let fade = (t / 0.006).min(1.0) * (1.0 - t / 0.08).powi(2);
        pcm.extend_from_slice(&((phase.sin() * fade * 1800.0) as i16).to_le_bytes());
    }
    pcm
}

fn play(player: &str, data: &[u8], timeout: Duration) -> io::Result<()> {
    let mut child = Command::new(player)
        .args(["-q", "-t", "raw", "-f", "S16_LE", "-c", "1", "-r", "12000"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // One 1,920-byte cue fits inside the minimum Linux pipe capacity.
    let result = (|| {
        child.stdin.take().expect("piped stdin").write_all(data)?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Audio playback timed out",
        ))
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    if result?.success() {
        Ok(())
    } else {
        Err(io::Error::other("Audio output unavailable"))
    }
}

pub struct Sound {
    cues: SyncSender<bool>,
    failures: Receiver<()>,
    muted_by_error: bool,
}

impl Sound {
    pub fn new() -> Self {
        Self::with_player(PLAYER)
    }

    pub(super) fn with_player(player: &str) -> Self {
        let player = player.to_owned();
        let (cues, receive) = mpsc::sync_channel(1);
        let (errors, failures) = mpsc::sync_channel(1);
        // Keep playback failure independent from the display and runner.
        let _ = thread::Builder::new()
            .name("console-audio".into())
            .spawn(move || {
                while let Ok(high) = receive.recv() {
                    if play(&player, &samples(high), Duration::from_secs(1)).is_err() {
                        let _ = errors.try_send(());
                    }
                }
            });
        Self {
            cues,
            failures,
            muted_by_error: false,
        }
    }

    pub fn cue(&mut self, high: bool) {
        if !self.muted_by_error {
            let _ = self.cues.try_send(high);
        }
    }

    pub fn failed(&mut self, enabled: bool) -> bool {
        if !enabled {
            self.muted_by_error = false;
            let _ = self.failures.try_recv();
        } else if !self.muted_by_error
            && !matches!(self.failures.try_recv(), Err(mpsc::TryRecvError::Empty))
        {
            self.muted_by_error = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
