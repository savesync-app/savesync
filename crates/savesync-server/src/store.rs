//! Content-addressed blob store: `blobs/ab/cdef…` holds the zstd-compressed file
//! whose BLAKE3 hash is `abcdef…`. Identical files are stored once, no matter how
//! many checkpoints, games or devices contain them.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn new(root: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&root)?;
        Ok(BlobStore { root })
    }

    pub fn path(&self, hash: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(&hash[2..])
    }

    /// Verifies and stores `data`. Returns the number of bytes on disk.
    pub fn put(&self, hash: &str, data: &[u8]) -> Result<u64> {
        if blake3::hash(data).to_hex().as_str() != hash {
            return Err(anyhow!("content does not match its hash"));
        }
        let path = self.path(hash);
        if let Ok(meta) = std::fs::metadata(&path) {
            return Ok(meta.len());
        }
        let compressed = zstd::encode_all(data, 7)?;
        write_atomic(&path, &compressed)?;
        Ok(compressed.len() as u64)
    }

    pub fn get(&self, hash: &str) -> Result<Vec<u8>> {
        let compressed = std::fs::read(self.path(hash)).map_err(|e| anyhow!("blob {hash} missing: {e}"))?;
        Ok(zstd::decode_all(compressed.as_slice())?)
    }

    pub fn delete(&self, hash: &str) {
        let _ = std::fs::remove_file(self.path(hash));
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
