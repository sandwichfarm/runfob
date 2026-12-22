//! Sector-aligned I/O shared by images and physical targets.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

use anyhow::{Context, Result, ensure};
use runfob_release::Component;
use sha2::{Digest, Sha256};

use super::{Extent, MIB, SECTOR};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Write,
    Verify,
}

enum Source<'a> {
    File(File, &'a Component),
    Memory(&'a [u8]),
}

pub(super) struct Region<'a> {
    name: &'a str,
    offset: u64,
    length: u64,
    source: Source<'a>,
}

impl<'a> Region<'a> {
    pub fn file(part: &'a Extent, file: File, component: &'a Component) -> Self {
        Self {
            name: &part.name,
            offset: part.offset,
            length: part.length,
            source: Source::File(file, component),
        }
    }

    pub fn memory(name: &'a str, offset: u64, bytes: &'a [u8]) -> Self {
        Self {
            name,
            offset,
            length: bytes.len() as u64,
            source: Source::Memory(bytes),
        }
    }

    fn transfer(
        &mut self,
        target: &mut (impl Read + Write + Seek),
        pass: Pass,
        buffer: &mut [u8],
        mut progress: impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        target.seek(SeekFrom::Start(self.offset))?;
        let mut digest = Sha256::new();
        let mut pos = 0;
        while pos < self.length {
            let count = (self.length - pos).min(buffer.len() as u64) as usize;
            let block = &mut buffer[..count];
            if pass == Pass::Verify {
                target.read_exact(block)?;
            }
            match &mut self.source {
                Source::File(file, component) => {
                    let valid = component.bytes.saturating_sub(pos).min(count as u64) as usize;
                    let (data, padding) = block.split_at_mut(valid);
                    if pass == Pass::Write {
                        file.read_exact(data)?;
                        padding.fill(0);
                    } else {
                        ensure!(padding.iter().all(|&b| b == 0), "nonzero partition padding");
                    }
                    digest.update(data);
                }
                Source::Memory(bytes) => {
                    let expected = &bytes[pos as usize..pos as usize + count];
                    if pass == Pass::Write {
                        block.copy_from_slice(expected);
                    } else {
                        ensure!(block == expected, "read-back mismatch");
                    }
                }
            }
            if pass == Pass::Write {
                target.write_all(block)?;
            }
            pos += count as u64;
            progress(count as u64)?;
        }
        // Check the bytes actually copied against the signed digest as well
        // as the data read back. An in-place change after preflight is fatal.
        if let Source::File(_, component) = &self.source {
            ensure!(
                hex::encode(digest.finalize()) == component.sha256,
                "SHA-256 mismatch for {}",
                component.filename
            );
        }
        Ok(())
    }
}

pub(super) fn write_and_verify(
    target: &mut File,
    capacity: u64,
    regions: &mut [Region<'_>],
    mut progress: impl FnMut(&str, u64, u64) -> Result<()>,
) -> Result<()> {
    // Unbuffered handles may require buffer addresses aligned to physical
    // sectors. Overallocate once to select a naturally aligned subslice.
    let mut storage = vec![0_u8; 2 * MIB as usize];
    let start = storage.as_ptr().align_offset(MIB as usize);
    let buffer = &mut storage[start..start + MIB as usize];
    let total = regions.iter().map(|r| r.length).sum();

    // Both ends must be readable before a destructive operation.
    for offset in [0, capacity - SECTOR] {
        target.seek(SeekFrom::Start(offset))?;
        target.read_exact(&mut buffer[..SECTOR as usize])?;
    }

    for (pass, phase) in [(Pass::Write, "Writing"), (Pass::Verify, "Verifying")] {
        let mut done = 0;
        progress(phase, 0, total)?;
        for region in &mut *regions {
            region
                .transfer(target, pass, buffer, |n| {
                    done += n;
                    if done < total {
                        progress(phase, done, total)?;
                    }
                    Ok(())
                })
                .with_context(|| format!("{phase} {}", region.name))?;
        }
        if pass == Pass::Write {
            target.sync_all().context("flushing the target")?;
        }
        super::check_target_length(target, capacity)?;
        progress(phase, done, total)?;
    }
    Ok(())
}
