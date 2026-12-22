//! Platform boundaries kept separate from the prompt state machine.
use crate::{
    artifacts::{Destination, publish},
    ui::Ui,
};
use anyhow::{Context, Result};
use runfob_core::{Credential, Profile, Scope, Secret};
use runfob_devices::Device;
use runfob_media::Image;
use runfob_release::Release;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) trait Backend {
    fn devices(&mut self) -> Result<Vec<Device>>;
    fn installation(&mut self, scope: &Scope, client: &str, key: &Secret) -> Result<u64>;
    fn groups(&mut self, org: &str, auth: &Credential) -> Result<Vec<runfob_github::Group>>;
    fn check(&mut self, scope: &Scope, auth: &Credential) -> Result<()>;
    fn release(&mut self, cache: Option<&Path>, token: Option<&Secret>) -> Result<Release>;
    fn download(
        &mut self,
        release: &Release,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()>;
    fn seal(&mut self, profile: &Profile, passphrase: &Secret) -> Result<Vec<u8>>;
    fn write(
        &mut self,
        destination: &Destination,
        confirmation: &str,
        image: &Image<'_>,
        ui: &mut dyn Ui,
    ) -> Result<()>;
}

type UsbWriter = fn(&Device, &str, &Image<'_>, &mut dyn FnMut(&str, u64, u64)) -> Result<()>;
type InterruptHandler = fn(Box<dyn FnMut() + Send>) -> Result<(), ctrlc::Error>;

/// Isolate the three process-wide operations from ordinary file operations.
/// Tests exercise the write controller without installing a signal handler or
/// requesting native access to any device.
pub(crate) struct System {
    scan: fn() -> Result<Vec<Device>>,
    write_usb: UsbWriter,
    on_interrupt: InterruptHandler,
}

impl Default for System {
    fn default() -> Self {
        Self {
            scan: runfob_devices::discover,
            write_usb: runfob_devices::write_with_progress,
            on_interrupt: ctrlc::try_set_handler,
        }
    }
}

impl Backend for System {
    fn devices(&mut self) -> Result<Vec<Device>> {
        (self.scan)()
    }

    fn installation(&mut self, scope: &Scope, client: &str, key: &Secret) -> Result<u64> {
        Ok(runfob_github::discover_installation(scope, client, key)?)
    }

    fn groups(&mut self, org: &str, auth: &Credential) -> Result<Vec<runfob_github::Group>> {
        Ok(runfob_github::list_groups(org, auth)?)
    }

    fn check(&mut self, scope: &Scope, auth: &Credential) -> Result<()> {
        runfob_github::Client::new(scope, auth)?
            .check_access()
            .map_err(Into::into)
    }

    fn release(&mut self, cache: Option<&Path>, token: Option<&Secret>) -> Result<Release> {
        match cache {
            Some(dir) => Release::load(dir).context("could not verify the local release"),
            None => Release::fetch(token).context("could not verify the release from GitHub. For a private build use --private-release or --release-dir"),
        }
    }

    fn download(
        &mut self,
        release: &Release,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        release.download(id, dir, token, progress)?;
        Ok(())
    }

    fn seal(&mut self, profile: &Profile, passphrase: &Secret) -> Result<Vec<u8>> {
        runfob_vault::create(profile, passphrase)
    }

    fn write(
        &mut self,
        destination: &Destination,
        confirmation: &str,
        image: &Image<'_>,
        ui: &mut dyn Ui,
    ) -> Result<()> {
        // Once the write starts, never leave a privileged writer unattended.
        let cancelled = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&cancelled);
        let physical = matches!(destination, Destination::Usb(_));
        (self.on_interrupt)(Box::new(move || {
            if physical {
                eprintln!(
                    "\nrunfob is writing. Leave the drive connected until verification finishes."
                );
            } else {
                signal.store(true, Ordering::Relaxed);
            }
        }))
        .context("could not protect the write from interruption")?;
        match destination {
            Destination::File(path) => publish(path, image, ui, &cancelled),
            Destination::Usb(device) => {
                (self.write_usb)(device, confirmation, image, &mut |phase, done, total| {
                    ui.progress(phase, done, total);
                }).context("USB operation incomplete. Do not boot this drive. Check the connection and restart runfob setup to select it again")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{EXAMPLE, Script, device, stage_cache};
    use runfob_core::Delivery;

    #[test]
    fn native_controller_handles_interrupts_without_touching_a_device() -> Result<()> {
        let mut system = System {
            scan: || Ok(vec![device()]),
            write_usb: |device, phrase, _, progress| {
                assert_eq!(phrase, device.confirmation());
                progress("Checking files", 1, 1);
                anyhow::bail!("fixture writer disconnected")
            },
            on_interrupt: |mut interrupt| {
                interrupt();
                Ok(())
            },
        };
        let drive = system.devices()?.remove(0);
        let release = runfob_release::fixtures::release(EXAMPLE);
        let cache = stage_cache()?;
        let vault = runfob_vault::fixtures::image();
        let image = Image {
            release: &release,
            dir: cache.path(),
            vault: &vault,
            tools: &[],
            delivery: Delivery::Download,
        };
        let mut dialog = Script::new(&[]);
        let phrase = drive.confirmation();
        let err = system
            .write(&Destination::Usb(drive), &phrase, &image, &mut dialog)
            .unwrap_err();
        assert!(err.to_string().contains("Do not boot"));
        assert!(dialog.transcript.contains("Checking files"));
        let path = cache.path().join("test.img");
        let target = Destination::File(path.clone());
        assert!(system.write(&target, "", &image, &mut dialog).is_err());
        assert!(!path.exists());
        system.on_interrupt = |_| Ok(());
        system.write(&target, "", &image, &mut dialog)?;
        assert!(path.is_file());
        Ok(())
    }
}
