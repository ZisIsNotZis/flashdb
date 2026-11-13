//! Bounded construction metadata. The persistent tile bytes remain FDBTILE3.
use super::{invalid, Fence, MAX_KEY};
use crate::crc::crc32c;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const DEFAULT_LIMIT: usize = 64 * 1024;
const CHARGE: usize = 128;
const BUFFER: usize = 4096;
static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) struct FenceBuffer {
    memory: Vec<Fence>,
    charge: usize,
    peak: usize,
    limit: usize,
    tile_path: PathBuf,
    spill: Option<BufWriter<File>>,
    path: Option<PathBuf>,
    count: u64,
}

impl FenceBuffer {
    pub fn new(tile: &Path) -> Self {
        Self {
            memory: Vec::new(),
            charge: 0,
            peak: 0,
            limit: DEFAULT_LIMIT,
            tile_path: tile.to_owned(),
            spill: None,
            path: None,
            count: 0,
        }
    }

    #[cfg(test)]
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }
    #[cfg(test)]
    pub fn peak(&self) -> usize {
        self.peak
    }

    pub fn push(&mut self, fence: Fence) -> io::Result<()> {
        let charge = CHARGE.saturating_add(fence.first_key.capacity());
        if self.spill.is_none() && self.charge.saturating_add(charge) > self.limit {
            let parent = self.tile_path.parent().unwrap_or_else(|| Path::new("."));
            let mut created = None;
            for _ in 0..1024 {
                let name = format!(
                    ".fences-{}-{}.tmp",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                );
                let path = parent.join(name);
                match OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(&path)
                {
                    Ok(file) => {
                        created = Some((path, file));
                        break;
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            }
            let (path, file) = created.ok_or_else(|| invalid("fence spool names exhausted"))?;
            self.path = Some(path);
            self.spill = Some(BufWriter::with_capacity(BUFFER, file));
            for old in std::mem::take(&mut self.memory) {
                write_fence(self.spill.as_mut().unwrap(), &old)?;
            }
            self.charge = 0;
        }
        if let Some(writer) = self.spill.as_mut() {
            write_fence(writer, &fence)?;
        } else {
            self.memory.push(fence);
            self.charge += charge;
            self.peak = self.peak.max(self.charge);
        }
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| invalid("fence count overflow"))?;
        Ok(())
    }

    pub fn reader(&mut self) -> io::Result<FenceReader> {
        let input = match self.spill.take() {
            Some(mut writer) => {
                writer.flush()?;
                let mut file = writer.into_inner().map_err(|error| error.into_error())?;
                file.seek(SeekFrom::Start(0))?;
                Some(BufReader::with_capacity(BUFFER, file))
            }
            None => None,
        };
        Ok(FenceReader {
            input,
            memory: std::mem::take(&mut self.memory).into_iter(),
            path: self.path.take(),
            remaining: std::mem::take(&mut self.count),
        })
    }
}

impl Drop for FenceBuffer {
    fn drop(&mut self) {
        drop(self.spill.take());
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn write_fence(writer: &mut impl Write, fence: &Fence) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(16 + fence.first_key.len());
    bytes.extend_from_slice(&(fence.first_key.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&fence.offset.to_le_bytes());
    bytes.extend_from_slice(&fence.len.to_le_bytes());
    bytes.extend_from_slice(&fence.first_key);
    writer.write_all(&bytes)?;
    writer.write_all(&crc32c(&bytes).to_le_bytes())
}

pub(super) struct FenceReader {
    input: Option<BufReader<File>>,
    memory: std::vec::IntoIter<Fence>,
    path: Option<PathBuf>,
    remaining: u64,
}

impl Iterator for FenceReader {
    type Item = io::Result<Fence>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let Some(input) = self.input.as_mut() else {
            return Some(
                self.memory
                    .next()
                    .ok_or_else(|| invalid("missing memory fence")),
            );
        };
        let result = (|| {
            let mut header = [0u8; 16];
            input.read_exact(&mut header)?;
            let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if len == 0 || len > MAX_KEY {
                return Err(invalid("invalid fence spool key length"));
            }
            let mut bytes = Vec::with_capacity(16 + len);
            bytes.extend_from_slice(&header);
            bytes.resize(16 + len, 0);
            input.read_exact(&mut bytes[16..])?;
            let mut crc = [0u8; 4];
            input.read_exact(&mut crc)?;
            if crc32c(&bytes) != u32::from_le_bytes(crc) {
                return Err(invalid("fence spool CRC mismatch"));
            }
            Ok(Fence {
                first_key: bytes[16..].to_vec(),
                offset: u64::from_le_bytes(header[4..12].try_into().unwrap()),
                len: u32::from_le_bytes(header[12..].try_into().unwrap()),
            })
        })();
        if result.is_err() {
            self.remaining = 0;
        }
        Some(result)
    }
}

impl Drop for FenceReader {
    fn drop(&mut self) {
        drop(self.input.take());
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn directory() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "flashdb-fence-spool-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn spill_is_bounded_and_preserves_all_fences_in_order() {
        let dir = directory();
        let mut buffer = FenceBuffer::new(&dir.join("candidate.tile"));
        buffer.set_limit(512);
        for index in 0..6000u64 {
            buffer
                .push(Fence {
                    first_key: index.to_be_bytes().to_vec(),
                    offset: index * 4096,
                    len: 4096,
                })
                .unwrap();
        }
        assert!(buffer.peak() <= 512);
        assert!(buffer.path.as_ref().unwrap().is_file());
        let mut count = 0u64;
        for fence in buffer.reader().unwrap() {
            let fence = fence.unwrap();
            assert_eq!(fence.first_key, count.to_be_bytes());
            assert_eq!(fence.offset, count * 4096);
            count += 1;
        }
        assert_eq!(count, 6000);
        drop(buffer);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn failed_or_abandoned_spool_cannot_leak_into_a_directory() {
        let dir = directory();
        let mut buffer = FenceBuffer::new(&dir.join("candidate.tile"));
        buffer.set_limit(0);
        buffer
            .push(Fence {
                first_key: b"key".to_vec(),
                offset: 4096,
                len: 4096,
            })
            .unwrap();
        buffer.spill.as_mut().unwrap().flush().unwrap();
        let path = buffer.path.as_ref().unwrap();
        let mut bytes = std::fs::read(path).unwrap();
        bytes[16] ^= 1;
        std::fs::write(path, bytes).unwrap();
        let mut reader = buffer.reader().unwrap();
        assert!(reader
            .next()
            .unwrap()
            .err()
            .unwrap()
            .to_string()
            .contains("CRC"));
        assert!(reader.next().is_none());
        drop(reader);
        drop(buffer);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir(dir).unwrap();
    }
}
