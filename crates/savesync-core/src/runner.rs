//! Background loop shared by the agent daemon and the desktop app: periodic full
//! syncs, file watching with debounce, and on-demand triggers.

use crate::sync::{Engine, SyncFilter};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{sleep_until, Instant};

/// Wait this long after the last file change before syncing, so a game that
/// writes its save in several steps is uploaded once, completely.
const DEBOUNCE: Duration = Duration::from_secs(20);
/// Inotify watches are a limited resource; beyond this we rely on the interval.
const MAX_WATCHED_DIRS: usize = 400;
/// How often the loop looks at the clocks to notice that the device slept (standby).
const CLOCK_CHECK: Duration = Duration::from_secs(20);
/// Offline: try again after these waits (then every interval), not only after the full interval.
/// After a start or a wake-up the Wi-Fi often needs a moment.
const OFFLINE_RETRY_SECS: [u64; 5] = [10, 20, 40, 90, 180];

/// Notices sleep: the monotonic clock stands still while a device sleeps, the wall clock does not.
struct SleepDetector {
    mono: Instant,
    wall: std::time::SystemTime,
}

impl SleepDetector {
    fn new() -> Self {
        SleepDetector { mono: Instant::now(), wall: std::time::SystemTime::now() }
    }

    /// True once after the device woke up from a sleep of more than a minute.
    fn woke_up(&mut self) -> bool {
        let (mono, wall) = (Instant::now(), std::time::SystemTime::now());
        let mono_passed = mono.duration_since(self.mono);
        let wall_passed = wall.duration_since(self.wall).unwrap_or_default();
        self.mono = mono;
        self.wall = wall;
        wall_passed > mono_passed + Duration::from_secs(60)
    }
}

pub enum Trigger {
    Sync(SyncFilter, Option<oneshot::Sender<Result<crate::sync::SyncReport, String>>>),
    FilesChanged,
    ConfigChanged,
}

#[derive(Clone)]
pub struct RunnerHandle {
    tx: mpsc::UnboundedSender<Trigger>,
}

impl RunnerHandle {
    /// Queue a sync and wait for its result.
    pub async fn sync(&self, filter: SyncFilter) -> Result<crate::sync::SyncReport, String> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(Trigger::Sync(filter, Some(tx))).map_err(|_| "sync loop stopped".to_string())?;
        rx.await.map_err(|_| "sync loop stopped".to_string())?
    }

    /// Queue a sync without waiting.
    pub fn kick(&self, filter: SyncFilter) {
        let _ = self.tx.send(Trigger::Sync(filter, None));
    }

    pub fn config_changed(&self) {
        let _ = self.tx.send(Trigger::ConfigChanged);
    }
}

pub fn spawn(engine: Arc<Engine>) -> RunnerHandle {
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = RunnerHandle { tx: tx.clone() };
    tokio::spawn(run(engine, tx, rx));
    handle
}

async fn run(engine: Arc<Engine>, tx: mpsc::UnboundedSender<Trigger>, mut rx: mpsc::UnboundedReceiver<Trigger>) {
    let mut watcher: Option<RecommendedWatcher> = None;
    let mut watched: Vec<PathBuf> = Vec::new();
    // First sync shortly after start.
    let mut next_full = Instant::now() + Duration::from_secs(3);
    let mut pending: Option<Instant> = None;
    let mut sleep = SleepDetector::new();
    let mut offline_streak = 0usize;

    loop {
        // Back from standby: sync soon, so the newest saves are there before the next game.
        if sleep.woke_up() {
            tracing::info!("woke up from sleep, syncing");
            next_full = next_full.min(Instant::now() + Duration::from_secs(2));
            offline_streak = 0;
        }
        let interval = Duration::from_secs(engine.config().interval_minutes.max(1) as u64 * 60);
        let wake = pending.map(|p| p.min(next_full)).unwrap_or(next_full);
        let mut replies = Vec::new();
        let filter = tokio::select! {
            _ = sleep_until(wake) => {
                pending = None;
                SyncFilter::All
            }
            _ = tokio::time::sleep(CLOCK_CHECK) => continue,
            msg = rx.recv() => match msg {
                None => return,
                Some(Trigger::FilesChanged) => {
                    pending = Some(Instant::now() + DEBOUNCE);
                    continue;
                }
                Some(Trigger::ConfigChanged) => {
                    next_full = Instant::now() + Duration::from_millis(200);
                    continue;
                }
                Some(Trigger::Sync(filter, reply)) => {
                    replies.extend(reply);
                    filter
                }
            }
        };

        let result = engine.sync(filter.clone()).await.map_err(|e| format!("{e:#}"));
        if let Err(e) = &result {
            tracing::warn!("sync failed: {e}");
        }
        for r in replies {
            let _ = r.send(result.clone());
        }
        let offline = engine.status().phase == crate::sync::Phase::Offline;
        if offline {
            // Try again soon, in growing steps: the network may just not be up yet.
            let wait = OFFLINE_RETRY_SECS.get(offline_streak).map(|s| Duration::from_secs(*s)).unwrap_or(interval);
            offline_streak += 1;
            next_full = Instant::now() + wait.min(interval);
        } else {
            offline_streak = 0;
            if filter == SyncFilter::All {
                next_full = Instant::now() + interval;
            }
        }

        // (Re)watch save folders.
        let cfg = engine.config();
        let mut dirs = if cfg.watch && !cfg.paused { engine.watch_dirs() } else { Vec::new() };
        dirs.truncate(MAX_WATCHED_DIRS);
        if dirs != watched {
            watcher = None;
            watched.clear();
            if !dirs.is_empty() {
                let tx2 = tx.clone();
                match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                    if let Ok(ev) = res {
                        let ours = ev.paths.iter().all(|p| p.to_string_lossy().ends_with(crate::fsglob::TEMP_SUFFIX));
                        if !ours && (ev.kind.is_modify() || ev.kind.is_create() || ev.kind.is_remove()) {
                            let _ = tx2.send(Trigger::FilesChanged);
                        }
                    }
                }) {
                    Ok(mut w) => {
                        for d in &dirs {
                            if w.watch(d, RecursiveMode::Recursive).is_ok() {
                                watched.push(d.clone());
                            }
                        }
                        watcher = Some(w);
                    }
                    Err(e) => tracing::warn!("file watching unavailable: {e}"),
                }
            }
            engine.set_watching(watched.len() as u32);
            // Keep the comparison stable even if some watches failed.
            watched = dirs;
        }
        let _ = &watcher;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_shows_as_a_jump_of_the_wall_clock() {
        let mut d = SleepDetector::new();
        assert!(!d.woke_up());
        // Two minutes passed on the wall clock, none on the monotonic one: the device slept.
        d.wall -= Duration::from_secs(120);
        assert!(d.woke_up());
        assert!(!d.woke_up(), "only once");
        // A small clock correction is not a sleep.
        d.wall -= Duration::from_secs(20);
        assert!(!d.woke_up());
    }
}
