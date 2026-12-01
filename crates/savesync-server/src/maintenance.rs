//! Background work after a save changed: apply the retention policy, delete
//! unreferenced blobs and refresh the browsable mirror in `<data>/library`.

use crate::state::Shared;
use crate::{db, retention};
use anyhow::Result;
use savesync_core::model::FileEntry;
use savesync_core::names::sanitize_dir_name;
use savesync_core::now_ms;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc;

const MIRROR_INDEX: &str = ".savesync.json";

pub async fn run(state: Shared, mut rx: mpsc::UnboundedReceiver<String>) {
    // Mirror everything once at start (covers upgrades and a freshly enabled mirror).
    {
        let s = state.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let ids: Vec<String> = db::games(&s.db()).map(|g| g.into_iter().map(|g| g.id).collect()).unwrap_or_default();
            for id in ids {
                if let Err(e) = mirror_game(&s, &id) {
                    tracing::warn!("mirror {id}: {e:#}");
                }
            }
            write_readme(&s.cfg.data);
        })
        .await;
    }
    let mut gc_due = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        tokio::select! {
            Some(first) = rx.recv() => {
                // Collect a burst of changes.
                let mut ids: HashSet<String> = HashSet::from([first]);
                while let Ok(id) = rx.try_recv() {
                    ids.insert(id);
                }
                let s = state.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    for id in ids {
                        if let Err(e) = prune_game(&s, &id) {
                            tracing::warn!("retention {id}: {e:#}");
                        }
                        if let Err(e) = mirror_game(&s, &id) {
                            tracing::warn!("mirror {id}: {e:#}");
                        }
                    }
                })
                .await;
            }
            _ = tokio::time::sleep_until(gc_due) => {
                let s = state.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Err(e) = prune_all(&s) { tracing::warn!("retention: {e:#}"); }
                    if let Err(e) = gc(&s) { tracing::warn!("garbage collection: {e:#}"); }
                })
                .await;
                gc_due = tokio::time::Instant::now() + Duration::from_secs(3600);
            }
        }
    }
}

pub fn prune_game(state: &Shared, game_id: &str) -> Result<usize> {
    let settings = state.settings();
    let conn = state.db();
    let Some(game) = db::game(&conn, game_id)? else { return Ok(0) };
    let policy = game.retention.unwrap_or(settings.retention);
    let snaps = db::snapshots(&conn, game_id)?;
    let delete = retention::plan(&snaps, policy, now_ms());
    for id in &delete {
        db::snapshot_delete(&conn, game_id, id)?;
    }
    if !delete.is_empty() {
        let text = if delete.len() == 1 {
            format!("Removed an old checkpoint (keeping the last {})", policy.keep_last)
        } else {
            format!("Removed {} old checkpoints (keeping the last {})", delete.len(), policy.keep_last)
        };
        db::log(&conn, "prune", Some(game_id), None, &text)?;
    }
    Ok(delete.len())
}

pub fn prune_all(state: &Shared) -> Result<()> {
    let ids: Vec<String> = db::games(&state.db())?.into_iter().map(|g| g.id).collect();
    for id in ids {
        prune_game(state, &id)?;
    }
    Ok(())
}

/// Deletes blobs that no checkpoint references anymore (with a grace period for uploads in flight).
///
/// It decides and deletes in one go, with the database and the blob store locked: a checkpoint
/// made in between could otherwise use a blob that is about to go.
pub fn gc(state: &Shared) -> Result<usize> {
    let _gate = state.blob_cleanup();
    let conn = state.db();
    let referenced = db::referenced_hashes(&conn)?;
    let mut n = 0;
    for h in db::blobs_older_than(&conn, now_ms() - 3600 * 1000)? {
        if !referenced.contains(&h) {
            db::blob_delete(&conn, &h)?;
            state.blobs.delete(&h);
            n += 1;
        }
    }
    if n > 0 {
        tracing::info!("removed {n} unused blobs");
    }
    Ok(n)
}

/// `<winAppData>/Hades/Profile1.sav` → `winAppData/Hades/Profile1.sav`
pub fn display_path(canonical: &str) -> String {
    canonical
        .split('/')
        .filter(|c| !c.is_empty() && *c != "." && *c != "..")
        .map(|c| sanitize_dir_name(c.trim_start_matches('<').trim_end_matches('>')))
        .collect::<Vec<_>>()
        .join("/")
}

fn library_dir(state: &Shared) -> PathBuf {
    state.cfg.data.join("library")
}

/// Keeps `<data>/library/<Game title>/` equal to the game's current checkpoint.
pub fn mirror_game(state: &Shared, game_id: &str) -> Result<()> {
    let enabled = state.settings().mirror;
    let (game, previous_dir, detail) = {
        let conn = state.db();
        let game = db::game(&conn, game_id)?;
        let prev = db::game_mirror_dir(&conn, game_id)?;
        let detail = match game.as_ref().and_then(|g| g.head.clone()) {
            Some(h) => db::snapshot(&conn, game_id, &h)?,
            None => None,
        };
        (game, prev, detail)
    };
    let lib = library_dir(state);
    let (Some(game), true, Some(detail)) = (game, enabled, detail) else {
        if let Some(prev) = previous_dir {
            let _ = std::fs::remove_dir_all(lib.join(&prev));
            db::game_set_mirror_dir(&state.db(), game_id, None)?;
        }
        return Ok(());
    };

    // Pick a folder name: the title, made unique if another game already uses it.
    let taken: HashSet<String> =
        db::mirror_dirs(&state.db())?.into_iter().filter(|(id, _)| id != game_id).map(|(_, d)| d).collect();
    let base = sanitize_dir_name(&game.title);
    let mut name = base.clone();
    let mut i = 2;
    while taken.contains(&name) {
        name = format!("{base} ({i})");
        i += 1;
    }
    let dir = lib.join(&name);
    if let Some(prev) = &previous_dir {
        if prev != &name && lib.join(prev).exists() {
            std::fs::create_dir_all(&lib)?;
            std::fs::rename(lib.join(prev), &dir)?;
        }
    }
    std::fs::create_dir_all(&dir)?;
    sync_dir(state, &dir, &detail.files)?;
    db::game_set_mirror_dir(&state.db(), game_id, Some(&name))?;
    Ok(())
}

fn sync_dir(state: &Shared, dir: &Path, files: &[FileEntry]) -> Result<()> {
    let index_path = dir.join(MIRROR_INDEX);
    let old: BTreeMap<String, String> =
        std::fs::read(&index_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut new = BTreeMap::new();
    for f in files {
        let rel = display_path(&f.path);
        if rel.is_empty() {
            continue;
        }
        let target = dir.join(&rel);
        if old.get(&rel) != Some(&f.hash) || !target.exists() {
            let data = state.blobs.get(&f.hash)?;
            crate::store::write_atomic(&target, &data)?;
            if f.mtime > 0 {
                if let Ok(file) = std::fs::File::options().write(true).open(&target) {
                    let t = std::time::UNIX_EPOCH + Duration::from_millis(f.mtime as u64);
                    let _ = file.set_times(std::fs::FileTimes::new().set_modified(t));
                }
            }
        }
        new.insert(rel, f.hash.clone());
    }
    for rel in old.keys() {
        if !new.contains_key(rel) {
            let _ = std::fs::remove_file(dir.join(rel));
        }
    }
    remove_empty_dirs(dir);
    std::fs::write(index_path, serde_json::to_vec_pretty(&new)?)?;
    Ok(())
}

fn remove_empty_dirs(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            if e.path().is_dir() {
                remove_empty_dirs(&e.path());
                let _ = std::fs::remove_dir(e.path());
            }
        }
    }
}

fn write_readme(data: &Path) {
    let text = "SaveSync data folder\n====================\n\n\
library/      Plain copy of the CURRENT save of every game. Browse it, copy from it,\n\
              back it up. Changes made here are NOT synced back; restore older\n\
              checkpoints in the web console instead.\n\
blobs/        All checkpoints, deduplicated and zstd-compressed (content addressed).\n\
covers/       Cover images.\n\
cache/        Downloaded game databases (safe to delete).\n\
savesync.db   Games, checkpoints, devices and settings (SQLite).\n\n\
Back up this whole folder to back up everything.\n";
    let _ = std::fs::write(data.join("README.txt"), text);
}

#[cfg(test)]
mod tests {
    #[test]
    fn display_paths() {
        assert_eq!(super::display_path("<winAppData>/Hades/Profile1.sav"), "winAppData/Hades/Profile1.sav");
        assert_eq!(super::display_path("<save>/../../etc/passwd"), "save/etc/passwd");
    }
}
