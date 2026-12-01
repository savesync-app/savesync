//! Which checkpoints to keep.
//!
//! Always kept: the current checkpoint, pinned ones, the newest `keep_last`, the
//! newest of each of the last `keep_daily` days and `keep_weekly` weeks, and
//! conflict copies younger than 30 days.

use chrono::{Datelike, Local, TimeZone};
use savesync_core::model::{Retention, Snapshot, SnapshotKind};
use std::collections::HashSet;

const CONFLICT_GRACE_MS: i64 = 30 * 24 * 3600 * 1000;

/// Returns the ids of snapshots to delete. `snaps` may be in any order.
pub fn plan(snaps: &[Snapshot], r: Retention, now: i64) -> Vec<String> {
    let mut sorted: Vec<&Snapshot> = snaps.iter().collect();
    sorted.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));

    let mut keep: HashSet<&str> = HashSet::new();
    for s in &sorted {
        if s.is_head || s.pinned || (s.kind == SnapshotKind::Conflict && now - s.created_at < CONFLICT_GRACE_MS) {
            keep.insert(&s.id);
        }
    }
    // Conflict copies don't count towards the "last N" saves.
    let regular: Vec<&&Snapshot> = sorted.iter().filter(|s| s.kind != SnapshotKind::Conflict).collect();
    for s in regular.iter().take(r.keep_last as usize) {
        keep.insert(&s.id);
    }
    let mut days = HashSet::new();
    let mut weeks = HashSet::new();
    for s in &regular {
        let Some(t) = Local.timestamp_millis_opt(s.created_at).single() else { continue };
        let day = (t.year(), t.ordinal());
        if days.len() < r.keep_daily as usize && days.insert(day) {
            keep.insert(&s.id);
        }
        let week = (t.iso_week().year(), t.iso_week().week());
        if weeks.len() < r.keep_weekly as usize && weeks.insert(week) {
            keep.insert(&s.id);
        }
    }
    sorted.iter().filter(|s| !keep.contains(s.id.as_str())).map(|s| s.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(id: &str, at: i64) -> Snapshot {
        Snapshot {
            id: id.into(),
            game_id: "g".into(),
            parent: None,
            created_at: at,
            device_id: None,
            device_name: None,
            source_kind: None,
            source_label: None,
            kind: SnapshotKind::Auto,
            label: None,
            pinned: false,
            file_count: 1,
            total_size: 1,
            digest: String::new(),
            is_head: false,
        }
    }

    const H: i64 = 3600 * 1000;
    const D: i64 = 24 * H;

    #[test]
    fn keeps_last_n_head_and_pinned() {
        let now = 1_700_000_000_000;
        let mut snaps: Vec<Snapshot> = (0..10).map(|i| snap(&format!("s{i}"), now - i * 60_000)).collect();
        snaps[0].is_head = true;
        snaps[9].pinned = true;
        let del = plan(&snaps, Retention { keep_last: 3, keep_daily: 0, keep_weekly: 0 }, now);
        assert_eq!(del, vec!["s3", "s4", "s5", "s6", "s7", "s8"]);
    }

    #[test]
    fn keeps_one_per_day() {
        let now = 1_700_000_000_000;
        // two per day over 5 days
        let snaps: Vec<Snapshot> = (0..10).map(|i| snap(&format!("s{i}"), now - (i / 2) * D - (i % 2) * H)).collect();
        let del = plan(&snaps, Retention { keep_last: 1, keep_daily: 3, keep_weekly: 0 }, now);
        // keep s0 (last), and newest of the 3 newest days: s0, s2, s4
        for kept in ["s0", "s2", "s4"] {
            assert!(!del.contains(&kept.to_string()), "{kept} should be kept");
        }
        assert_eq!(del.len(), 7);
    }

    #[test]
    fn recent_conflicts_are_kept() {
        let now = 1_700_000_000_000;
        let mut c = snap("c", now - 5 * D);
        c.kind = SnapshotKind::Conflict;
        let mut old = snap("old", now - 40 * D);
        old.kind = SnapshotKind::Conflict;
        let snaps = vec![snap("a", now), c, old];
        let del = plan(&snaps, Retention { keep_last: 1, keep_daily: 0, keep_weekly: 0 }, now);
        assert_eq!(del, vec!["old"]);
    }
}
