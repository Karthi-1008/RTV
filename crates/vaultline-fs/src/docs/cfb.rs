//! Just enough of the OLE2 / Compound File Binary format to read named streams
//! out of legacy Word, Excel and PowerPoint files. Read-only, whole file in
//! memory (capped), every index bounds-checked: a damaged file yields `None`.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::{corrupt, DocError, MAX_LEGACY_FILE};

const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
const FREE: u32 = 0xFFFF_FFFF;
const STREAM_CAP: usize = 48 * 1024 * 1024;

struct Entry {
    name: String,
    kind: u8,
    start: u32,
    size: u64,
}

pub struct Cfb {
    data: Vec<u8>,
    sector_size: usize,
    mini_size: usize,
    cutoff: u64,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    entries: Vec<Entry>,
    mini_stream: Vec<u8>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Cfb {
    pub fn open(path: &Path) -> Result<Cfb, DocError> {
        let mut data = Vec::new();
        File::open(path)?.take(MAX_LEGACY_FILE).read_to_end(&mut data)?;
        if data.len() < 512 || data[..8] != MAGIC {
            return Err(corrupt("this is not an Office 97-2003 file"));
        }
        let bad = || corrupt("the file structure is damaged");

        let sector_shift = u16_at(&data, 0x1E).ok_or_else(bad)?;
        let mini_shift = u16_at(&data, 0x20).ok_or_else(bad)?;
        if !(7..=16).contains(&sector_shift) || mini_shift > sector_shift {
            return Err(bad());
        }
        let sector_size = 1usize << sector_shift;
        let mini_size = 1usize << mini_shift;
        let first_dir = u32_at(&data, 0x30).ok_or_else(bad)?;
        let cutoff = u32_at(&data, 0x38).ok_or_else(bad)? as u64;
        let first_mini_fat = u32_at(&data, 0x3C).ok_or_else(bad)?;
        let first_difat = u32_at(&data, 0x44).ok_or_else(bad)?;

        let mut cfb = Cfb {
            data,
            sector_size,
            mini_size,
            cutoff,
            fat: Vec::new(),
            mini_fat: Vec::new(),
            entries: Vec::new(),
            mini_stream: Vec::new(),
        };

        // FAT sector ids: 109 in the header, the rest in a DIFAT chain.
        let mut fat_sectors: Vec<u32> = Vec::new();
        for i in 0..109 {
            let id = u32_at(&cfb.data, 0x4C + i * 4).ok_or_else(bad)?;
            if id < END_OF_CHAIN {
                fat_sectors.push(id);
            }
        }
        let mut difat = first_difat;
        let mut guard = 0;
        while difat < END_OF_CHAIN && guard < 4096 {
            guard += 1;
            let Some(sector) = cfb.sector(difat) else { break };
            let per = sector_size / 4 - 1;
            for i in 0..per {
                if let Some(id) = u32_at(sector, i * 4) {
                    if id < END_OF_CHAIN {
                        fat_sectors.push(id);
                    }
                }
            }
            difat = u32_at(sector, per * 4).unwrap_or(END_OF_CHAIN);
        }
        let mut fat = Vec::with_capacity(fat_sectors.len() * (sector_size / 4));
        for id in fat_sectors {
            if let Some(sector) = cfb.sector(id) {
                for i in 0..sector_size / 4 {
                    fat.push(u32_at(sector, i * 4).unwrap_or(FREE));
                }
            }
        }
        cfb.fat = fat;

        // Directory.
        let dir = cfb.read_chain(first_dir, None);
        for chunk in dir.chunks_exact(128) {
            let name_len = (u16_at(chunk, 0x40).unwrap_or(0) as usize).min(64);
            let units: Vec<u16> = chunk[..name_len.saturating_sub(2)]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            cfb.entries.push(Entry {
                name: String::from_utf16_lossy(&units),
                kind: chunk[0x42],
                start: u32_at(chunk, 0x74).unwrap_or(END_OF_CHAIN),
                size: u32_at(chunk, 0x78).unwrap_or(0) as u64,
            });
        }
        let root = cfb.entries.iter().find(|e| e.kind == 5).map(|e| (e.start, e.size));
        if let Some((start, size)) = root {
            cfb.mini_stream = cfb.read_chain(start, Some(size as usize));
        }
        let mini = cfb.read_chain(first_mini_fat, None);
        cfb.mini_fat = mini
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(cfb)
    }

    fn sector(&self, id: u32) -> Option<&[u8]> {
        let start = (id as usize).checked_add(1)?.checked_mul(self.sector_size)?;
        self.data.get(start..start.checked_add(self.sector_size)?)
    }

    fn read_chain(&self, start: u32, limit: Option<usize>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut id = start;
        let mut hops = 0usize;
        while id < END_OF_CHAIN && hops <= self.fat.len() + 1 && out.len() < STREAM_CAP {
            let Some(sector) = self.sector(id) else { break };
            out.extend_from_slice(sector);
            id = self.fat.get(id as usize).copied().unwrap_or(END_OF_CHAIN);
            hops += 1;
        }
        if let Some(limit) = limit {
            out.truncate(limit);
        }
        out
    }

    /// The named stream (case-insensitive), or `None`.
    pub fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.kind == 2 && e.name.eq_ignore_ascii_case(name))?;
        let size = entry.size.min(STREAM_CAP as u64) as usize;
        if entry.size < self.cutoff {
            let mut out = Vec::with_capacity(size);
            let mut id = entry.start;
            let mut hops = 0usize;
            while id < END_OF_CHAIN && hops <= self.mini_fat.len() + 1 && out.len() < size {
                let at = (id as usize).checked_mul(self.mini_size)?;
                out.extend_from_slice(self.mini_stream.get(at..at + self.mini_size)?);
                id = self.mini_fat.get(id as usize).copied().unwrap_or(END_OF_CHAIN);
                hops += 1;
            }
            out.truncate(size);
            Some(out)
        } else {
            Some(self.read_chain(entry.start, Some(size)))
        }
    }

    pub fn has_stream(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.kind == 2 && e.name.eq_ignore_ascii_case(name))
    }
}
