use crate::model::{Reading, Window};

const SAME_CYCLE_TOLERANCE_SECS: i64 = 120;
const USAGE_CHANGE_EPSILON: f64 = 0.05;
/// The provider's servers lag behind each other, so answers can go back by a fraction of a point.
const SERVER_JITTER_PERCENT: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    Official,
    Session,
}

pub fn merge(old: Option<&Reading>, new: &Reading, trust: Trust) -> Reading {
    let Some(old) = old else {
        let mut first = new.clone();
        first.changed_at = first.read_at;
        return first;
    };
    match trust {
        Trust::Official => merge_official(old, new),
        Trust::Session => merge_session(old, new),
    }
}

fn merge_official(old: &Reading, new: &Reading) -> Reading {
    if new.read_at < old.read_at {
        return old.clone();
    }
    let label = new.label.clone().or_else(|| old.label.clone());
    let windows: Vec<Window> = new
        .windows
        .iter()
        .map(|w| without_jitter(find_window(&old.windows, w), w))
        .collect();
    let changed_at = compute_changed_at(old, &windows, new.read_at);
    Reading {
        id: new.id.clone(),
        source: new.source,
        label,
        read_at: new.read_at,
        changed_at,
        is_current: new.is_current,
        windows,
    }
}

fn without_jitter(old_w: Option<&Window>, new_w: &Window) -> Window {
    let mut window = new_w.clone();
    if let Some(old_w) = old_w.filter(|o| same_cycle(o.resets_at, new_w.resets_at)) {
        let drop = old_w.used_percent - new_w.used_percent;
        if drop > 0.0 && drop < SERVER_JITTER_PERCENT {
            window.used_percent = old_w.used_percent;
        }
    }
    window
}

fn merge_session(old: &Reading, new: &Reading) -> Reading {
    let mut windows = Vec::with_capacity(old.windows.len().max(new.windows.len()));
    for old_w in &old.windows {
        match find_window(&new.windows, old_w) {
            Some(new_w) => windows.push(pick_session_window(old_w, new_w, new.read_at)),
            None => windows.push(old_w.clone()),
        }
    }
    for new_w in &new.windows {
        if find_window(&old.windows, new_w).is_none() {
            windows.push(new_w.clone());
        }
    }

    let any_window_changed = windows != old.windows;
    let read_at = if any_window_changed {
        new.read_at
    } else {
        old.read_at
    };
    let changed_at = if any_window_changed {
        compute_changed_at(old, &windows, read_at)
    } else {
        old.changed_at
    };
    let label = new.label.clone().or_else(|| old.label.clone());

    Reading {
        id: old.id.clone(),
        source: old.source,
        label,
        read_at,
        changed_at,
        is_current: new.is_current,
        windows,
    }
}

fn pick_session_window(old_w: &Window, new_w: &Window, now: i64) -> Window {
    match (old_w.resets_at, new_w.resets_at) {
        (_, None) => {
            if old_w.resets_at.is_none_or(|r| r <= now) {
                new_w.clone()
            } else {
                old_w.clone()
            }
        }
        (None, Some(_)) => new_w.clone(),
        (Some(old_r), Some(new_r)) => {
            if old_r <= now && new_r > now {
                new_w.clone()
            } else if (old_r - new_r).abs() <= SAME_CYCLE_TOLERANCE_SECS {
                if new_w.used_percent > old_w.used_percent {
                    new_w.clone()
                } else {
                    old_w.clone()
                }
            } else if new_r > old_r {
                new_w.clone()
            } else {
                old_w.clone()
            }
        }
    }
}

fn find_window<'a>(windows: &'a [Window], target: &Window) -> Option<&'a Window> {
    windows
        .iter()
        .find(|w| w.group == target.group && w.kind == target.kind)
}

fn compute_changed_at(old: &Reading, merged: &[Window], new_read_at: i64) -> i64 {
    let changed = merged
        .iter()
        .any(|w| window_changed(find_window(&old.windows, w), w));
    if changed { new_read_at } else { old.changed_at }
}

fn window_changed(old_w: Option<&Window>, merged_w: &Window) -> bool {
    let Some(ow) = old_w else {
        return true;
    };
    if !same_cycle(ow.resets_at, merged_w.resets_at) {
        return true;
    }
    merged_w.used_percent - ow.used_percent > USAGE_CHANGE_EPSILON
}

fn same_cycle(a: Option<i64>, b: Option<i64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => (x - y).abs() <= SAME_CYCLE_TOLERANCE_SECS,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Source, Window};

    fn make_reading(read_at: i64, changed_at: i64, windows: Vec<Window>) -> Reading {
        Reading {
            id: "claude:u1".to_string(),
            source: Source::Claude,
            label: Some("a@b.com".to_string()),
            read_at,
            changed_at,
            is_current: true,
            windows,
        }
    }

    fn five_hour(used: f64, resets_at: Option<i64>) -> Window {
        Window {
            group: None,
            kind: Kind::FiveHour,
            used_percent: used,
            resets_at,
        }
    }

    #[test]
    fn merge_official_newer_replaces_even_when_usage_drops() {
        let old = make_reading(1000, 1000, vec![five_hour(60.0, Some(5000))]);
        let new = make_reading(1100, 1100, vec![five_hour(20.0, Some(5000))]);
        let merged = merge(Some(&old), &new, Trust::Official);
        assert_eq!(merged.read_at, 1100);
        assert_eq!(merged.windows[0].used_percent, 20.0);
    }

    #[test]
    fn merge_official_ignores_a_tiny_drop_within_a_cycle() {
        // Seen for real: Google's answers alternate between 25.173 and 25.651.
        let old = make_reading(1000, 1000, vec![five_hour(25.651, Some(5000))]);
        let new = make_reading(1100, 1100, vec![five_hour(25.173, Some(5000))]);
        let merged = merge(Some(&old), &new, Trust::Official);
        assert_eq!(merged.windows[0].used_percent, 25.651);
        assert_eq!((merged.read_at, merged.changed_at), (1100, 1000));

        let next_cycle = make_reading(1200, 1200, vec![five_hour(25.173, Some(9000))]);
        let merged = merge(Some(&old), &next_cycle, Trust::Official);
        assert_eq!(merged.windows[0].used_percent, 25.173);
    }

    #[test]
    fn merge_official_older_is_ignored() {
        let old = make_reading(2000, 1900, vec![five_hour(40.0, Some(5000))]);
        let new = make_reading(1500, 1500, vec![five_hour(80.0, Some(5000))]);
        let merged = merge(Some(&old), &new, Trust::Official);
        assert_eq!(merged, old);
    }

    #[test]
    fn merge_official_keeps_old_label_when_new_missing() {
        let old = make_reading(1000, 1000, vec![five_hour(10.0, Some(5000))]);
        let mut new = make_reading(1100, 1100, vec![five_hour(20.0, Some(5000))]);
        new.label = None;
        let merged = merge(Some(&old), &new, Trust::Official);
        assert_eq!(merged.label.as_deref(), Some("a@b.com"));
        assert_eq!(merged.changed_at, 1100);
    }

    #[test]
    fn merge_session_same_window_keeps_higher_usage() {
        let old = make_reading(1000, 1000, vec![five_hour(40.0, Some(5000))]);
        let new = make_reading(1200, 1200, vec![five_hour(30.0, Some(5001))]);
        let merged = merge(Some(&old), &new, Trust::Session);
        assert_eq!(merged.windows[0].used_percent, 40.0);
        assert_eq!(merged.read_at, 1000);
        assert_eq!(merged.changed_at, 1000);
    }

    #[test]
    fn merge_session_idle_old_window_never_overrides_new_window() {
        let old = make_reading(2000, 2000, vec![five_hour(15.0, Some(9000))]);
        let new = make_reading(2100, 2100, vec![five_hour(85.0, Some(5000))]);
        let merged = merge(Some(&old), &new, Trust::Session);
        assert_eq!(merged.windows[0].resets_at, Some(9000));
        assert_eq!(merged.windows[0].used_percent, 15.0);
        assert_eq!(merged.read_at, 2000);
    }

    #[test]
    fn merge_session_new_window_replaces_expired() {
        let old = make_reading(1000, 1000, vec![five_hour(90.0, Some(1500))]);
        let new = make_reading(2000, 2000, vec![five_hour(5.0, Some(7000))]);
        let merged = merge(Some(&old), &new, Trust::Session);
        assert_eq!(merged.windows[0].resets_at, Some(7000));
        assert_eq!(merged.windows[0].used_percent, 5.0);
        assert_eq!(merged.read_at, 2000);
        assert_eq!(merged.changed_at, 2000);
    }

    #[test]
    fn merge_session_unstarted_does_not_clear_active_window() {
        let old = make_reading(1000, 1000, vec![five_hour(35.0, Some(5000))]);
        let new = make_reading(1200, 1200, vec![five_hour(0.0, None)]);
        let merged = merge(Some(&old), &new, Trust::Session);
        assert_eq!(merged.windows[0].resets_at, Some(5000));
        assert_eq!(merged.windows[0].used_percent, 35.0);
        assert_eq!(merged.read_at, 1000);
    }

    #[test]
    fn merge_changed_at_ignores_tiny_jitter() {
        let old = make_reading(1000, 1000, vec![five_hour(40.0, Some(5000))]);
        let new = make_reading(1200, 1200, vec![five_hour(40.04, Some(5000))]);
        let merged = merge(Some(&old), &new, Trust::Session);
        assert_eq!(merged.windows[0].used_percent, 40.04);
        assert_eq!(merged.read_at, 1200);
        assert_eq!(merged.changed_at, 1000);
    }
}
