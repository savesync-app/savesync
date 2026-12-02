//! Reads a LevelDB folder, as Hydra Launcher keeps its library in one. Read only and without
//! taking its `LOCK`, so it works while the launcher runs. The format is LevelDB's own
//! (`doc/log_format.md`, `doc/table_format.md`): the newest write of a key wins, and deleted
//! keys are left out.

use std::collections::HashMap;
use std::path::Path;

/// Every key and value in the database at `dir`.
pub fn read(dir: &Path) -> std::io::Result<HashMap<Vec<u8>, Vec<u8>>> {
    let mut newest: HashMap<Vec<u8>, (u64, Option<Vec<u8>>)> = HashMap::new();
    let mut put = |key: &[u8], seq: u64, value: Option<&[u8]>| {
        if newest.get(key).is_none_or(|(s, _)| *s < seq) {
            newest.insert(key.to_vec(), (seq, value.map(<[u8]>::to_vec)));
        }
    };
    for e in std::fs::read_dir(dir)? {
        let path = e?.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "log" | "ldb" | "sst") {
            continue;
        }
        // A file LevelDB just removed after a compaction: its keys are in a newer one.
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if ext == "log" {
            read_log(&bytes, &mut put);
        } else {
            read_table(&bytes, &mut put);
        }
    }
    Ok(newest.into_iter().filter_map(|(k, (_, v))| Some((k, v?))).collect())
}

type Put<'a> = dyn FnMut(&[u8], u64, Option<&[u8]>) + 'a;

const BLOCK: usize = 32 * 1024;

/// A log: 32 KiB blocks of records (checksum, length, type), a write batch split over
/// records of type first, middle and last when it does not fit.
fn read_log(bytes: &[u8], put: &mut Put) {
    let mut batch = Vec::new();
    let mut at = 0;
    while at + 7 <= bytes.len() {
        let left = BLOCK - at % BLOCK;
        if left < 7 {
            at += left; // the block's zero-filled trailer
            continue;
        }
        let len = u16::from_le_bytes([bytes[at + 4], bytes[at + 5]]) as usize;
        let kind = bytes[at + 6];
        let Some(data) = bytes.get(at + 7..at + 7 + len) else { break };
        at += 7 + len;
        match kind {
            1 => read_batch(data, put),
            2 => batch = data.to_vec(),
            3 => batch.extend_from_slice(data),
            4 => {
                batch.extend_from_slice(data);
                read_batch(&batch, put);
                batch.clear();
            }
            _ => {}
        }
    }
}

/// A write batch: sequence number, count, then puts (1, key, value) and deletes (0, key).
fn read_batch(rep: &[u8], put: &mut Put) {
    let mut r = Bytes(rep);
    let (Some(seq), Some(count)) = (r.take(8), r.take(4)) else { return };
    let seq = u64::from_le_bytes(seq.try_into().unwrap());
    let count = u32::from_le_bytes(count.try_into().unwrap());
    for i in 0..u64::from(count) {
        let (Some(kind), Some(key)) = (r.byte(), r.slice()) else { return };
        match kind {
            1 => {
                let Some(value) = r.slice() else { return };
                put(key, seq + i, Some(value));
            }
            0 => put(key, seq + i, None),
            _ => return,
        }
    }
}

const TABLE_MAGIC: u64 = 0xdb4775248b80fb57;

/// A table: data blocks, an index block pointing at them and a 48-byte footer. Its keys end
/// in 8 bytes: the sequence number and whether it is a put (1) or a delete (0).
fn read_table(bytes: &[u8], put: &mut Put) -> Option<()> {
    let footer = bytes.get(bytes.len().checked_sub(48)?..)?;
    if u64::from_le_bytes(footer[40..].try_into().ok()?) != TABLE_MAGIC {
        return None;
    }
    let mut f = Bytes(&footer[..40]);
    let _metaindex = (f.varint()?, f.varint()?);
    let index = block(bytes, f.varint()?, f.varint()?)?;
    for (_, handle) in entries(&index)? {
        let mut h = Bytes(&handle);
        let data = block(bytes, h.varint()?, h.varint()?)?;
        for (key, value) in entries(&data)? {
            let Some(split) = key.len().checked_sub(8) else { continue };
            let tag = u64::from_le_bytes(key[split..].try_into().unwrap());
            match tag & 0xff {
                1 => put(&key[..split], tag >> 8, Some(&value)),
                0 => put(&key[..split], tag >> 8, None),
                _ => {}
            }
        }
    }
    Some(())
}

/// A block's contents, followed in the file by its type (0 plain, 1 Snappy) and a checksum.
fn block(file: &[u8], offset: u64, size: u64) -> Option<Vec<u8>> {
    let (start, size) = (usize::try_from(offset).ok()?, usize::try_from(size).ok()?);
    let end = start.checked_add(size)?;
    let raw = file.get(start..end)?;
    match file.get(end)? {
        0 => Some(raw.to_vec()),
        1 => snap::raw::Decoder::new().decompress_vec(raw).ok(),
        _ => None,
    }
}

/// A block's entries: keys share a prefix with the one before, and a list of restart points
/// ends the block.
fn entries(block: &[u8]) -> Option<Vec<(Vec<u8>, Vec<u8>)>> {
    let restarts = u32::from_le_bytes(block.get(block.len().checked_sub(4)?..)?.try_into().ok()?) as usize;
    let end = block.len().checked_sub(restarts.checked_mul(4)?.checked_add(4)?)?;
    let mut r = Bytes(&block[..end]);
    let mut key = Vec::new();
    let mut out = Vec::new();
    while !r.0.is_empty() {
        let (shared, own, len) = (r.varint()? as usize, r.varint()? as usize, r.varint()? as usize);
        if shared > key.len() {
            return None;
        }
        key.truncate(shared);
        key.extend_from_slice(r.take(own)?);
        out.push((key.clone(), r.take(len)?.to_vec()));
    }
    Some(out)
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// A length as varint, then that many bytes.
    fn slice(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.varint()?).ok()?;
        self.take(n)
    }
}

#[cfg(test)]
mod tests;
