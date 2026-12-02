use super::*;
use std::path::PathBuf;

fn json(db: &HashMap<Vec<u8>, Vec<u8>>, key: &str) -> Option<serde_json::Value> {
    db.get(key.as_bytes()).map(|v| serde_json::from_slice(v).unwrap())
}

/// `hydra-db` was written by classic-level 3.0.0, the LevelDB Hydra uses, the way Hydra writes
/// it (json values, sublevels). First session: preferences, games 2 and 3 and 120 cache
/// entries, compacted into a Snappy table when it opened again. Second session, still in the
/// log: game 3 changed, game 2 deleted, game 4 added.
#[test]
fn reads_a_database_written_by_classic_level() {
    let db = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/leveldb/hydra-db")).unwrap();
    assert_eq!(json(&db, "userPreferences").unwrap()["downloadsPath"], "/games");
    assert_eq!(json(&db, "!games!steam:3").unwrap()["title"], "After");
    assert_eq!(json(&db, "!games!steam:4").unwrap()["title"], "New");
    assert!(json(&db, "!games!steam:2").is_none());
    let cache = db.keys().filter(|k| k.starts_with(b"!gameShopCache!")).count();
    assert_eq!(cache, 120);
    assert_eq!(json(&db, "!gameShopCache!steam:77:en").unwrap()["name"], "Game 77");
}

const BLOCK: usize = 32 * 1024;

fn batch(seq: u64, ops: &[(&str, Option<&[u8]>)]) -> Vec<u8> {
    let mut b = seq.to_le_bytes().to_vec();
    b.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    for (key, value) in ops {
        b.push(value.is_some() as u8);
        for part in std::iter::once(key.as_bytes()).chain(*value) {
            let mut n = part.len();
            while n >= 0x80 {
                b.push((n as u8) | 0x80);
                n >>= 7;
            }
            b.push(n as u8);
            b.extend_from_slice(part);
        }
    }
    b
}

/// A log as LevelDB writes it: records split at block ends, short block ends zero-filled.
fn log(batches: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in batches {
        let (mut rest, mut first) = (&b[..], true);
        loop {
            let left = BLOCK - out.len() % BLOCK;
            if left < 7 {
                out.resize(out.len() + left, 0);
                continue;
            }
            let n = rest.len().min(left - 7);
            let last = n == rest.len();
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&(n as u16).to_le_bytes());
            out.push(match (first, last) {
                (true, true) => 1,
                (true, false) => 2,
                (false, false) => 3,
                (false, true) => 4,
            });
            out.extend_from_slice(&rest[..n]);
            (rest, first) = (&rest[n..], false);
            if last {
                break;
            }
        }
    }
    out
}

fn tmp() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("savesync-leveldb-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn joins_a_write_split_over_blocks() {
    let big = vec![b'x'; 80 * 1024];
    let dir = tmp();
    let bytes = log(&[
        batch(1, &[("a", Some(b"1".as_slice())), ("gone", Some(b"1".as_slice()))]),
        batch(3, &[("big", Some(big.as_slice()))]),
        batch(4, &[("gone", None), ("a", Some(b"2".as_slice()))]),
    ]);
    assert!(bytes.len() > 2 * BLOCK);
    std::fs::write(dir.join("000003.log"), bytes).unwrap();
    let db = read(&dir).unwrap();
    assert_eq!(db.get(&b"big"[..]), Some(&big));
    assert_eq!(db.get(&b"a"[..]).map(Vec::as_slice), Some(&b"2"[..]));
    assert!(!db.contains_key(&b"gone"[..]));
    let _ = std::fs::remove_dir_all(dir);
}
