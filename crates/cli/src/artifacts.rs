use crate::{
    args::{Args, worker_label},
    backend::Backend,
    ui::{Kind, Ui, clean},
};
use anyhow::{Context, Result, bail, ensure};
use runfob_core::{Delivery, Secret, VERSION};
use runfob_devices::Device;
use runfob_media::{Image, minimum_bytes};
use runfob_release::Release;
use runfob_vault::VAULT_BYTES;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

pub(crate) enum Destination {
    File(PathBuf),
    Usb(Device),
}

impl Destination {
    pub fn label(&self) -> String {
        match self {
            Self::Usb(d) => clean(&d.label()),
            Self::File(path) => format!("new image at {}", clean(&path.to_string_lossy())),
        }
    }
}

pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KiB", bytes as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GiB", bytes as f64 / 1_073_741_824.0),
    }
}

pub(crate) fn bundles(tools: &[String], delivery: Delivery) -> Vec<&str> {
    let mut ids = vec!["efi", "host"];
    if delivery == Delivery::Preload {
        ids.push("worker");
        ids.extend(tools.iter().map(String::as_str));
    }
    ids
}

pub(crate) fn bytes(release: &Release, ids: &[&str]) -> Result<u64> {
    ids.iter()
        .try_fold(0, |sum, id| Ok(sum + release.component(id)?.bytes))
}

pub(crate) fn sizes(release: &Release, tools: &[String], delivery: Delivery) -> Result<String> {
    let staged = bytes(release, &bundles(tools, delivery))?;
    let boot = bytes(release, &bundles(tools, Delivery::Preload))? - staged;
    let capacity = minimum_bytes(release, tools, delivery)?;
    Ok(format!(
        "{} on USB or image ({capacity} bytes minimum)\n{} to stage now · {} to fetch into RAM per boot",
        size(capacity),
        size(staged),
        size(boot)
    ))
}

pub(crate) fn plan(args: &Args, backend: &mut dyn Backend) -> Result<String> {
    let tools = args.tools.clone().unwrap_or_default().0;
    let delivery = args.delivery.unwrap_or_default();
    let output = if delivery == Delivery::Download {
        "download at boot"
    } else {
        "preload"
    };
    let components = bundles(&tools, delivery).join(", ");
    let labels = if tools.is_empty() {
        "none".into()
    } else {
        tools.join(", ")
    };
    let workers = worker_label(args.workers.unwrap_or_default());
    let detail = match &args.release_dir {
        Some(dir) => sizes(&backend.release(Some(dir), None)?, &tools, delivery)?,
        None => "Add --release-dir DIR to calculate sizes from a signed release.".to_owned(),
    };
    Ok(format!(
        "runfob {VERSION} · plan\nBoot target   x86-64 UEFI\nToolkits      {labels}\nDelivery      {output}\nOn drive      {components}\nWorker limit  {workers}\n{detail}\nNo credentials requested. No files or disks changed."
    ))
}

pub(crate) fn check_space(dir: &Path, required: u64) -> Result<()> {
    let available = fs4::available_space(dir).context("could not measure available space")?;
    ensure!(
        available >= required,
        "insufficient space. {} required, {} available",
        size(required),
        size(available)
    );
    Ok(())
}

pub(crate) fn check_output(path: &Path, capacity: u64) -> Result<&Path> {
    ensure!(path.file_name().is_some(), "choose a new image filename");
    match fs::symlink_metadata(path) {
        Ok(_) => bail!("the output already exists. Choose a new filename"),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e).context("cannot inspect the output path"),
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(dir.is_dir(), "choose an existing output directory");
    check_space(dir, capacity)?;
    Ok(dir)
}

/// Publish only a complete, flushed image. A racing creator always keeps its file.
fn write_new(
    path: &Path,
    capacity: u64,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    let parent = check_output(path, capacity)?;
    let mut partial =
        NamedTempFile::new_in(parent).context("could not create the image in this directory")?;
    let output = partial.as_file_mut();
    output.set_len(capacity)?;
    write(output)?;
    output.sync_all()?;
    partial
        .persist_noclobber(path)
        .map_err(std::io::Error::from)
        .context("could not publish the image without replacing an existing file")?;
    Ok(())
}

pub(crate) fn publish(
    path: &Path,
    image: &Image<'_>,
    ui: &mut dyn Ui,
    cancelled: &AtomicBool,
) -> Result<()> {
    let capacity = minimum_bytes(image.release, image.tools, image.delivery)?;
    write_new(path, capacity, |file| {
        image.write_checked(file, capacity, |phase, done, total| {
            ensure!(
                !cancelled.load(Ordering::Relaxed),
                "image creation cancelled"
            );
            ui.progress(phase, done, total);
            Ok(())
        })
    })
}

/// The cache is immutable. Fresh downloads live only for this one write.
pub(crate) enum Staged<'a> {
    Local(&'a Path),
    Fetched(TempDir),
}

impl Staged<'_> {
    pub fn path(&self) -> &Path {
        match self {
            Self::Local(dir) => dir,
            Self::Fetched(temp) => temp.path(),
        }
    }
}

pub(crate) fn stage<'a>(
    release: &Release,
    ids: &[&str],
    cache: Option<&'a Path>,
    token: Option<&Secret>,
    backend: &mut dyn Backend,
    ui: &mut dyn Ui,
) -> Result<Staged<'a>> {
    let staged = match cache {
        Some(dir) => Staged::Local(dir),
        None => {
            check_space(&std::env::temp_dir(), bytes(release, ids)?)?;
            let mut staging = tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                staging.permissions(fs::Permissions::from_mode(0o700));
            }
            let dir = staging.prefix("runfob-").tempdir()?;
            release.save(dir.path())?;
            Staged::Fetched(dir)
        }
    };
    let dir = staged.path();
    for &id in ids {
        let component = release.component(id)?;
        if cache.is_none() {
            let phase = format!("Downloading {id}");
            backend.download(release, id, dir, token, &mut |n| {
                ui.progress(&phase, n, component.bytes)
            })?;
        }
        let path = dir.join(&component.filename);
        release
            .verify_file(id, &path)
            .with_context(|| format!("could not verify {id}"))?;
        ui.show(
            Kind::Info,
            &format!("Verified {id} · {}", size(component.bytes)),
        )?;
    }
    Ok(staged)
}

pub(crate) fn regular(path: &Path) -> Result<File> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular file"
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "expected a regular file");
    Ok(file)
}

fn encrypted_partition(path: &Path) -> Result<Vec<u8>> {
    let file = regular(path).context("cannot open the encrypted profile")?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() == VAULT_BYTES,
        "expected a regular {} encrypted profile file",
        size(VAULT_BYTES)
    );
    let mut bytes = vec![];
    file.take(VAULT_BYTES + 1).read_to_end(&mut bytes)?;
    runfob_vault::check_image(&bytes)?;
    Ok(bytes)
}

pub(crate) fn image(
    args: &Args,
    vault: &Path,
    path: &Path,
    backend: &mut dyn Backend,
    ui: &mut dyn Ui,
) -> Result<()> {
    let cache = args
        .release_dir
        .as_deref()
        .context("image requires --release-dir DIR")?;
    ensure!(
        !args.private_release && args.workers.is_none(),
        "image reads a local cache and a sealed profile. Omit --private-release and --workers"
    );
    let tools = args.tools.clone().unwrap_or_default().0;
    let delivery = args.delivery.unwrap_or_default();
    let release = backend.release(Some(cache), None)?;
    check_output(path, minimum_bytes(&release, &tools, delivery)?)?;
    let partition = encrypted_partition(vault)?;
    let staged = stage(
        &release,
        &bundles(&tools, delivery),
        Some(cache),
        None,
        backend,
        ui,
    )?;
    let image = Image {
        release: &release,
        dir: staged.path(),
        vault: &partition,
        tools: &tools,
        delivery,
    };
    backend.write(&Destination::File(path.into()), "", &image, ui)?;
    ui.show(
        Kind::Finish,
        "New image verified. The encrypted profile must match the selected toolkits and delivery.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_write_and_racing_creator_preserve_the_output() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usb.img");
        assert!(write_new(&path, 512, |_| bail!("read-back failed")).is_err());
        assert_eq!(dir.path().read_dir()?.count(), 0);
        assert!(write_new(&path, 512, |_| Ok(fs::write(&path, b"keep")?)).is_err());
        assert_eq!(fs::read(&path)?, b"keep");
        let publish_empty = |target: &Path| write_new(target, 512, |_| Ok(()));
        assert!(publish_empty(&path).is_err());
        let fresh = dir.path().join("fresh.img");
        publish_empty(&fresh)?;
        assert_eq!(fresh.metadata()?.len(), 512);
        assert_eq!(fs::read(&path)?, b"keep");
        assert!(check_output(Path::new(""), 512).is_err());
        // An uninspectable path must not be treated as an available filename.
        let invalid = dir.path().join("bad\0name.img");
        let error = check_output(&invalid, 512).unwrap_err();
        assert_eq!(error.to_string(), "cannot inspect the output path");
        assert!(check_output(&path.join("nested"), 512).is_err());
        assert!(check_output(&dir.path().join("missing/target"), 512).is_err());
        assert!(check_space(dir.path(), u64::MAX).is_err());
        Ok(())
    }
}
