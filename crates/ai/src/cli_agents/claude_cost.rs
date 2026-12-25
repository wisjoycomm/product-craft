//! What one Claude Code turn costs (#1187). Its `total_cost_usd` is the cost of the whole session,
//! so a turn that resumed a session reports everything before it too: a live check (2026-11-09)
//! showed the second of two resumed turns reporting $0.00350 where its own tokens cost $0.00147.
//! A turn's cost is therefore the total now less the total kept for the same session after the last
//! turn; a new session's cost is its total; a resumed session with no kept total has no cost,
//! rather than its whole running total.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file in the config folder that keeps each session's last total.
const FILE: &str = "claude-session-costs.json";
const VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Kept {
    version: u32,
    /// Claude Code's session id → the session's running total (USD) after its last turn.
    #[serde(default)]
    totals: BTreeMap<String, f64>,
}

/// Where the kept totals live, in the config folder.
pub fn path_in(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE)
}

/// What the file holds. A missing or malformed file keeps nothing and is written again, so a
/// resumed turn has no cost rather than an inflated one. A file we can't read, or one written by
/// a newer version, is left alone: writing over it would erase other sessions' totals.
enum Stored {
    Kept(Kept),
    Empty,
    Unwritable,
}

fn load(path: &Path) -> Stored {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Kept>(&bytes) {
            Ok(kept) if kept.version == VERSION => Stored::Kept(kept),
            Ok(_) => Stored::Unwritable,
            Err(_) => Stored::Empty,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Stored::Empty,
        Err(_) => Stored::Unwritable,
    }
}

/// The running total kept for `session` after its last turn, if it is known.
pub fn kept_total(path: &Path, session: &str) -> Option<f64> {
    match load(path) {
        Stored::Kept(kept) => kept.totals.get(session).copied(),
        Stored::Empty | Stored::Unwritable => None,
    }
}

/// The cost of a question answered from a fork of `builder_session`: the fork reports the whole
/// session's running total, so its own cost is what the total added since the builder's last turn.
/// No kept builder total means the question's cost is unknown, never the whole session's total.
pub fn fork_cost(path: &Path, builder_session: &str, total: Option<f64>) -> Option<f64> {
    fork_cost_from(kept_total(path, builder_session), total)
}

/// [`fork_cost`] from a builder total read before the question started, so a build that advances
/// the same session meanwhile cannot hide the question's cost.
pub fn fork_cost_from(before: Option<f64>, total: Option<f64>) -> Option<f64> {
    let total = total.filter(|t| t.is_finite() && *t >= 0.0)?;
    let before = before.filter(|t| t.is_finite() && *t >= 0.0)?;
    Some((total - before).max(0.0))
}

/// The cost of a turn that ran in `session`, which resumed `resumed` (None: a new session), given
/// the running total Claude Code reported. Keeps the new total for the next turn.
pub fn turn_cost(path: Option<&Path>, resumed: Option<&str>, session: Option<&str>, total: Option<f64>) -> Option<f64> {
    let total = total.filter(|t| t.is_finite() && *t >= 0.0)?;
    let Some(session) = session.or(resumed) else {
        // Without an id nothing can be kept: a new session's total is still its cost.
        return resumed.is_none().then_some(total);
    };
    let Some(path) = path else {
        return resumed.is_none().then_some(total);
    };
    // Builds and questions end turns at once, some in other processes: each reads, adds its own and
    // writes, so without this one would put back another's older total and its next turn would count
    // twice. Held until this returns; a lock that can't be had only loses that.
    let lock = product_craft_platform::fs::open_lock_file(&path.with_extension("lock"), true).ok();
    if let Some(Err(e)) = lock.as_ref().map(std::fs::File::lock) {
        log::warn!("couldn't lock the kept session totals: {e}");
    }
    let (mut kept, writable) = match load(path) {
        Stored::Kept(kept) => (kept, true),
        Stored::Empty => (Kept { version: VERSION, totals: BTreeMap::new() }, true),
        Stored::Unwritable => (Kept { version: VERSION, totals: BTreeMap::new() }, false),
    };
    let cost = match resumed {
        None => Some(total),
        Some(_) => kept.totals.get(session).map(|before| (total - before).max(0.0)),
    };
    if !writable {
        log::warn!("not keeping Claude Code's session cost: {} can't be read or was written by a newer version", path.display());
        return cost;
    }
    kept.totals.insert(session.to_string(), total);
    match serde_json::to_vec_pretty(&kept) {
        Ok(bytes) => {
            if let Err(e) = product_craft_platform::write_atomic(path, &bytes) {
                log::warn!("couldn't keep Claude Code's session cost in {}: {}", path.display(), e.message);
            }
        }
        Err(e) => log::warn!("couldn't encode Claude Code's session cost: {e}"),
    }
    cost
}

/// The input and output tokens of a Codex turn, whose `turn.completed` counts the whole thread, so
/// a turn that resumed one reports every turn before it too (0.179.0, 2026-12-24: 25 requests
/// reported as 34.5M tokens where they read 6.5M). None: a resumed thread with no kept count.
// ponytail: kept beside Claude Code's totals, as numbers under prefixed ids (exact to 2^53); give
// them a file of their own if either format changes.
pub fn codex_turn_tokens(path: Option<&Path>, resumed: Option<&str>, thread: Option<&str>, input: u64, output: u64) -> Option<(u64, u64)> {
    let added = |what: &str, total: u64| {
        let key = |id: &str| format!("codex-{what}:{id}");
        turn_cost(path, resumed.map(key).as_deref(), thread.map(key).as_deref(), Some(total as f64)).map(|n| n as u64)
    };
    // Both are kept, even when the first isn't known.
    let (input, output) = (added("in", input), added("out", output));
    Some((input?, output?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept_total(path: &Path, session: &str) -> Option<f64> {
        match load(path) {
            Stored::Kept(kept) => kept.totals.get(session).copied(),
            Stored::Empty | Stored::Unwritable => None,
        }
    }

    /// The live check (2026-11-09, Claude Haiku 5.5): turn 1 reported $0.00203302; turn 2 reported
    /// $0.00350053, a running total. Its own tokens (2 in, 12,121 cache read, 6,723 cache write, 3
    /// out) cost $0.00146751, which is what the turn now reports.
    #[test]
    fn a_resumed_turn_costs_what_it_added_not_the_running_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        assert_eq!(turn_cost(Some(&path), None, Some("s1"), Some(0.00203302)), Some(0.00203302), "a new session's first turn");
        let second = turn_cost(Some(&path), Some("s1"), Some("s1"), Some(0.00350053)).unwrap();
        assert!((second - 0.00146751).abs() < 1e-9, "{second}");
        assert_eq!(kept_total(&path, "s1"), Some(0.00350053), "kept for the next turn");
        let third = turn_cost(Some(&path), Some("s1"), Some("s1"), Some(0.00500000)).unwrap();
        assert!((third - 0.00149947).abs() < 1e-9, "{third}");
    }

    /// The counts Codex reported for one thread's first turns (2026-12-24): each is the thread's.
    #[test]
    fn a_resumed_codex_turn_counts_only_the_tokens_it_added() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        let turn = |resumed, input, output| codex_turn_tokens(Some(&path), resumed, Some("t"), input, output);
        assert_eq!(turn(None, 8_175_352, 6_633), Some((8_175_352, 6_633)));
        assert_eq!(turn(Some("t"), 14_800_240, 13_927), Some((6_624_888, 7_294)));
        assert_eq!(turn(Some("t"), 18_119_554, 16_138), Some((3_319_314, 2_211)));
        let old = |input, output| codex_turn_tokens(Some(&path), Some("old"), Some("old"), input, output);
        assert_eq!(old(500, 50), None, "an older version's thread: its whole count is never one turn's");
        assert_eq!(old(700, 60), Some((200, 10)), "known again from the next turn");
    }

    /// Turns that end at the same moment each keep their own total.
    #[test]
    fn turns_that_end_together_keep_every_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        std::thread::scope(|s| {
            for id in 0..8 {
                let path = &path;
                s.spawn(move || {
                    let id = format!("s{id}");
                    turn_cost(Some(path), None, Some(&id), Some(1.0));
                    for total in 2..10 {
                        assert_eq!(turn_cost(Some(path), Some(&id), Some(&id), Some(f64::from(total))), Some(1.0), "{id}");
                    }
                });
            }
        });
    }

    /// Sessions are summed to the same total whatever the number of turns.
    #[test]
    fn the_turns_of_a_session_add_up_to_its_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        let totals = [0.01, 0.025, 0.04, 0.041];
        let mut sum = turn_cost(Some(&path), None, Some("s"), Some(totals[0])).unwrap();
        for pair in totals.windows(2) {
            sum += turn_cost(Some(&path), Some("s"), Some("s"), Some(pair[1])).unwrap();
        }
        assert!((sum - totals[3]).abs() < 1e-12, "{sum}");
    }

    /// A resumed session with no kept total (an older version's run, a lost file) has no cost:
    /// its running total is never counted as one turn.
    #[test]
    fn a_resumed_session_with_nothing_kept_has_no_cost_and_keeps_its_total_for_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        assert_eq!(turn_cost(Some(&path), Some("old"), Some("old"), Some(3.5)), None);
        assert_eq!(turn_cost(Some(&path), Some("old"), Some("old"), Some(3.75)), Some(0.25));
    }

    /// A fork (a question's copy) has its own id: nothing it reports is the builder's session's cost.
    #[test]
    fn a_fork_with_its_own_id_has_no_cost_and_leaves_the_session_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        turn_cost(Some(&path), None, Some("s1"), Some(1.0));
        assert_eq!(turn_cost(Some(&path), Some("s1"), Some("copy"), Some(1.2)), None);
        assert_eq!(kept_total(&path, "s1"), Some(1.0), "the builder's session keeps its own total");
    }

    /// A question's fork reports the builder's whole running total; what it added is its own cost.
    #[test]
    fn a_questions_fork_costs_what_it_added_since_the_builders_last_turn() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        turn_cost(Some(&path), None, Some("builder"), Some(1.0));
        let cost = fork_cost(&path, "builder", Some(1.2)).unwrap();
        assert!((cost - 0.2).abs() < 1e-9, "{cost}");
        assert_eq!(kept_total(&path, "builder"), Some(1.0), "the question doesn't replace the builder's total");
        assert_eq!(fork_cost(&path, "builder", Some(0.9)), Some(0.0), "a total that went down costs nothing, not less");
        assert_eq!(fork_cost(&path, "missing", Some(1.2)), None, "no kept baseline means the cost is unknown");
        for total in [None, Some(f64::NAN), Some(-1.0), Some(f64::INFINITY)] {
            assert_eq!(fork_cost(&path, "builder", total), None, "{total:?}");
        }
        let cost = fork_cost_from(Some(1.0), Some(1.2)).unwrap();
        assert!((cost - 0.2).abs() < 1e-9, "{cost}");
        assert_eq!(fork_cost_from(None, Some(1.2)), None);
        assert_eq!(fork_cost_from(Some(f64::NAN), Some(1.2)), None);
        std::fs::write(&path, r#"{"version": 2, "totals": {"builder": 1.0}}"#).unwrap();
        assert_eq!(fork_cost(&path, "builder", Some(1.2)), None, "a newer file isn't read");
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(fork_cost(&path, "builder", Some(1.2)), None, "a damaged file keeps nothing");
    }

    /// A total that went down (the session was restarted under the same id) costs nothing, not less.
    #[test]
    fn a_total_that_went_down_costs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        turn_cost(Some(&path), None, Some("s"), Some(2.0));
        assert_eq!(turn_cost(Some(&path), Some("s"), Some("s"), Some(1.5)), Some(0.0));
    }

    /// No total, or a total that isn't a number of dollars, is no cost at all.
    #[test]
    fn a_missing_or_invalid_total_is_no_cost() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        for total in [None, Some(f64::NAN), Some(-1.0), Some(f64::INFINITY)] {
            assert_eq!(turn_cost(Some(&path), None, Some("s"), total), None, "{total:?}");
        }
    }

    /// A damaged file keeps nothing, and a later write replaces it.
    #[test]
    fn a_damaged_file_keeps_nothing_and_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(turn_cost(Some(&path), Some("s"), Some("s"), Some(2.0)), None, "nothing kept, so no cost");
        assert_eq!(kept_total(&path, "s"), Some(2.0), "the file is rewritten");
    }

    /// A file written by a newer version is left exactly as it is: writing over it would erase
    /// the totals another build kept. The turn still has the cost it can tell from its own total.
    #[test]
    fn a_file_from_a_newer_version_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        let newer = br#"{"version": 2, "totals": {"s": 1.0}}"#;
        std::fs::write(&path, newer).unwrap();
        assert_eq!(turn_cost(Some(&path), Some("s"), Some("s"), Some(2.0)), None, "nothing readable kept");
        assert_eq!(turn_cost(Some(&path), None, Some("new"), Some(0.5)), Some(0.5), "a new session keeps its cost");
        assert_eq!(std::fs::read(&path).unwrap(), newer, "the newer file is untouched");
    }

    /// Without a folder to keep totals in, a new session still has its cost and a resumed one none.
    #[test]
    fn without_a_folder_only_new_sessions_have_a_cost() {
        assert_eq!(turn_cost(None, None, Some("s"), Some(0.5)), Some(0.5));
        assert_eq!(turn_cost(None, Some("s"), Some("s"), Some(0.9)), None);
    }
}
