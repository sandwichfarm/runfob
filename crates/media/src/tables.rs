//! Build the GPT in memory. The GPT library can seek to the end of this virtual
//! device and write individual fields without issuing unaligned device I/O.
use std::io::{self, Read, Seek, SeekFrom, Write};

use anyhow::Result;
use gpt::{
    GptConfig,
    disk::LogicalBlockSize,
    mbr::ProtectiveMBR,
    partition_types::{EFI, LINUX_FS},
};

use super::{Partition, SECTOR};

// 128 entries of 128 bytes, one header on each end, plus LBA 0 at the front.
const ARRAY: usize = 128 * 128;
const FRONT: usize = ARRAY + 2 * SECTOR as usize;
const BACK: usize = ARRAY + SECTOR as usize;

#[derive(Debug)]
pub(super) struct Tables {
    pub primary: Vec<u8>,
    pub backup: Vec<u8>,
    capacity: u64,
    position: u64,
}

impl Tables {
    pub fn build(capacity: u64, partitions: &[Partition<'_>]) -> Result<Self> {
        let mut tables = Self {
            primary: vec![0; FRONT],
            backup: vec![0; BACK],
            capacity,
            position: 0,
        };
        let sectors = capacity / SECTOR;
        let mbr = ProtectiveMBR::with_lb_size((sectors - 1).try_into().unwrap_or(u32::MAX));
        mbr.overwrite_lba0(&mut tables)?;
        let mut disk = GptConfig::new()
            .logical_block_size(LogicalBlockSize::Lb512)
            .writable(true)
            .create_from_device(tables, None)?;
        for (index, partition) in partitions.iter().enumerate() {
            let extent = &partition.extent;
            disk.add_partition_at(
                &extent.name,
                index as u32 + 1,
                extent.offset / SECTOR,
                extent.length / SECTOR,
                if index == 0 { EFI } else { LINUX_FS },
                0,
            )?;
        }
        Ok(disk.write()?)
    }

    fn window(&mut self) -> io::Result<&mut [u8]> {
        if self.position < FRONT as u64 {
            return Ok(&mut self.primary[self.position as usize..]);
        }
        let offset = self
            .position
            .checked_sub(self.capacity - BACK as u64)
            .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(&mut self.backup[offset as usize..])
    }
}

impl Seek for Tables {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.position = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.capacity.checked_add_signed(n),
        }
        .filter(|&n| n <= self.capacity)
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

impl Read for Tables {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = (&*self.window()?).read(buf)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Write for Tables {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let count = self.window()?.write(buf)?;
        self.position += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
