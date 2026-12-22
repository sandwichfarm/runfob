use crate::{
    Component, INDEX, MAX_INDEX, Release, SIGNATURE,
    github::{self, Source},
};
use anyhow::{Context, Result, ensure};
use runfob_core::Secret;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(crate) fn bounded(reader: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max,
        "release metadata exceeds {max} bytes"
    );
    Ok(bytes)
}

// Named pipes and symlinks are never valid staged files. Open without
// following a link substituted between the directory lookup and the open.
fn regular(path: &Path) -> Result<File> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular release file"
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "expected a regular release file");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        check_attributes(metadata.file_attributes())?;
    }
    Ok(file)
}

#[cfg(windows)]
fn check_attributes(attributes: u32) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    ensure!(
        attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "unexpected release reparse point"
    );
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn reject_a_reparse_point_substituted_after_the_directory_lookup() {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    // The final guard checks the opened handle. Model a swap without racing
    // another thread or requiring permission to create symlinks.
    check_attributes(FILE_ATTRIBUTE_ARCHIVE).unwrap();
    let error =
        check_attributes(FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_REPARSE_POINT).unwrap_err();
    assert_eq!(error.to_string(), "unexpected release reparse point");
}

fn publish(staged: NamedTempFile, path: &Path) -> Result<()> {
    staged.as_file().sync_all()?;
    staged
        .persist_noclobber(path)
        .context("could not publish staged release file")?;
    Ok(())
}

impl Release {
    /// Read and authenticate the two small files in a local staging directory.
    pub fn load(dir: &Path) -> Result<Self> {
        let json = bounded(regular(&dir.join(INDEX))?, MAX_INDEX)?;
        let signature = bounded(regular(&dir.join(SIGNATURE))?, 64)?;
        Self::verify(&json, &signature)
    }

    /// Save the exact signed bytes in a fresh staging directory. Existing files
    /// are never overwritten. An interrupted pair cannot pass `load`.
    pub fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        for name in [INDEX, SIGNATURE] {
            ensure!(
                !dir.join(name).try_exists()?,
                "release metadata already present"
            );
        }
        for (name, data) in [(INDEX, &self.json), (SIGNATURE, &self.signature)] {
            let mut staged = NamedTempFile::new_in(dir)?;
            staged.write_all(data)?;
            publish(staged, &dir.join(name))?;
        }
        Ok(())
    }

    /// Verify a regular file, rejecting any extra bytes beyond the signed length.
    pub fn verify_file(&self, id: &str, path: &Path) -> Result<()> {
        self.open_verified(id, path, |_| {})?;
        Ok(())
    }

    /// Return the verified file rewound for transfer. Retaining this handle
    /// prevents a later path replacement from changing the source file.
    pub fn open_verified(&self, id: &str, path: &Path, progress: impl FnMut(u64)) -> Result<File> {
        let item = self.component(id)?;
        let mut file = regular(path)?;
        ensure!(
            file.metadata()?.len() == item.bytes,
            "incorrect length for {id}"
        );
        item.copy_verified(&mut file, io::sink(), progress)?;
        check_end(&mut file)?;
        file.rewind()?;
        Ok(file)
    }

    /// Verify the signed extent, leaving partition padding unread.
    pub fn verify_reader(&self, id: &str, reader: impl Read) -> Result<()> {
        self.component(id)?
            .copy_verified(reader, io::sink(), |_| {})
    }

    /// The callback receives the cumulative byte count for this component.
    /// A verified existing cache entry is reused. Partial files remain private
    /// until both length and digest have passed verification.
    pub fn download(
        &self,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        mut progress: impl FnMut(u64),
    ) -> Result<PathBuf> {
        self.download_from(id, dir, token, &mut progress, github::agent())
    }

    pub(crate) fn download_from(
        &self,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
        agent: ureq::Agent,
    ) -> Result<PathBuf> {
        let item = self.component(id)?;
        fs::create_dir_all(dir)?;
        let path = dir.join(&item.filename);
        if path.try_exists()? {
            self.open_verified(id, &path, progress)
                .context("invalid cached release file")?;
        } else {
            let mut staged = NamedTempFile::new_in(dir)?;
            let mut stream = Source::new(agent, token)?.asset(&item.filename)?;
            item.copy_verified(&mut stream, &mut staged, progress)?;
            check_end(stream)?;
            publish(staged, &path)?;
        }
        Ok(path)
    }
}

fn check_end(reader: impl Read) -> Result<()> {
    let mut trailing = Vec::new();
    reader.take(1).read_to_end(&mut trailing)?;
    ensure!(trailing.is_empty(), "unexpected trailing release bytes");
    Ok(())
}

impl Component {
    /// Copy the signed extent into private staging. The output must be
    /// discarded on any error, including a digest mismatch at the end.
    /// Extra bytes stay unread for the next IPC frame or partition padding.
    pub fn copy_verified(
        &self,
        mut reader: impl Read,
        mut writer: impl Write,
        mut progress: impl FnMut(u64),
    ) -> Result<()> {
        self.transfer(&mut reader, &mut writer, &mut progress)
    }

    // Keep a single copy of the streaming loop in the host and setup binaries,
    // regardless of the different file, IPC and HTTP reader types.
    fn transfer(
        &self,
        reader: &mut dyn Read,
        writer: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let mut copied = 0;
        while copied < self.bytes {
            let count = (self.bytes - copied).min(buffer.len() as u64) as usize;
            let block = &mut buffer[..count];
            reader
                .read_exact(block)
                .with_context(|| format!("could not read {}", self.filename))?;
            writer.write_all(block)?;
            hash.update(block);
            copied += count as u64;
            progress(copied);
        }
        ensure!(
            hex::encode(hash.finalize()) == self.sha256,
            "SHA-256 mismatch for {}",
            self.filename
        );
        Ok(())
    }
}
