//! Foreground activity timeline (Phase 7A).
//!
//! One sample per second of the window in front, folded into spans: the same app
//! and title keep extending one span, and a switch closes it and starts the next.
//! The agent keeps the last hour and reports it to the console; nothing is
//! persisted, so a restart starts a fresh timeline.
//!
//! Sampling is polling, not a `WinEventHook`: one cheap query per second is
//! simple to reason about and needs no hook lifetime, and the roadmap's 1 s diff
//! is what this provides. A secure desktop answers nothing and is skipped, so a
//! locked screen does not look like a switch to an empty app.

const KEEP_MS: i64 = 60 * 60 * 1000;
const MAX_ENTRIES: usize = 120;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub app: String,
    pub title: String,
    pub switch_ms: i64,
    pub seconds: u32,
}

#[derive(Debug, Default)]
pub struct Timeline {
    closed: Vec<Entry>,
    current: Option<Entry>,
    dirty: bool,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fold one sample. An empty app name changes nothing.
    pub fn record(&mut self, app: &str, title: &str, ts_ms: i64) {
        if app.trim().is_empty() {
            return;
        }
        if let Some(current) = self.current.as_mut() {
            if current.app == app && current.title == title {
                let seconds = ((ts_ms - current.switch_ms).max(0) / 1000) as u32;
                if seconds != current.seconds {
                    current.seconds = seconds;
                    self.dirty = true;
                }
                return;
            }
            // The span ends at this sample, so its seconds are finalized here:
            // `report` only brings the open span up to date.
            let mut finished = current.clone();
            finished.seconds = ((ts_ms - finished.switch_ms).max(0) / 1000) as u32;
            self.closed.push(finished);
        }
        self.current = Some(Entry {
            app: app.to_string(),
            title: title.to_string(),
            switch_ms: ts_ms,
            seconds: 0,
        });
        self.prune(ts_ms);
        self.dirty = true;
    }

    fn prune(&mut self, now_ms: i64) {
        self.closed
            .retain(|entry| now_ms - entry.switch_ms <= KEEP_MS);
        if self.closed.len() > MAX_ENTRIES {
            let drop = self.closed.len() - MAX_ENTRIES;
            self.closed.drain(..drop);
        }
    }

    /// Everything from the last hour, oldest first, with the open span included
    /// and its seconds brought up to `now_ms`.
    pub fn report(&mut self, now_ms: i64) -> Vec<Entry> {
        let mut entries = self.closed.clone();
        if let Some(current) = self.current.as_mut() {
            current.seconds = ((now_ms - current.switch_ms).max(0) / 1000) as u32;
            entries.push(current.clone());
        }
        self.dirty = false;
        entries
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_identical_samples_into_one_span() {
        let mut timeline = Timeline::new();
        timeline.record("code", "main.py — Code", 1_000);
        timeline.record("code", "main.py — Code", 4_000);
        timeline.record("code", "main.py — Code", 7_000);
        let entries = timeline.report(7_000);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].app, "code");
        assert_eq!(entries[0].seconds, 6);
    }

    #[test]
    fn a_new_title_starts_a_new_span_even_in_the_same_app() {
        let mut timeline = Timeline::new();
        timeline.record("code", "main.py — Code", 1_000);
        timeline.record("code", "help.md — Code", 11_000);
        let entries = timeline.report(12_000);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seconds, 10);
        assert_eq!(entries[1].title, "help.md — Code");
        assert_eq!(entries[1].seconds, 1);
    }

    #[test]
    fn an_empty_sample_is_not_a_switch() {
        let mut timeline = Timeline::new();
        timeline.record("code", "main.py — Code", 1_000);
        timeline.record("", "", 2_000);
        let entries = timeline.report(2_000);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].app, "code");
    }

    #[test]
    fn old_spans_are_dropped_and_the_list_is_capped() {
        let mut timeline = Timeline::new();
        let start = 1_700_000_000_000;
        timeline.record("first", "old", start);
        // Two hours later the first span is outside the kept hour.
        timeline.record("second", "new", start + 2 * KEEP_MS);
        let entries = timeline.report(start + 2 * KEEP_MS);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].app, "second");

        for index in 0..(MAX_ENTRIES + 20) {
            let ts = start + 2 * KEEP_MS + (index as i64 + 1) * 1_000;
            timeline.record("churn", &format!("window {index}"), ts);
        }
        let entries = timeline.report(start + 2 * KEEP_MS + 200_000);
        assert!(entries.len() <= MAX_ENTRIES + 1, "cap keeps the newest spans");
        assert_eq!(entries.last().unwrap().title, format!("window {}", MAX_ENTRIES + 19));
    }

    #[test]
    fn a_report_clears_dirty_and_a_new_sample_sets_it_again() {
        let mut timeline = Timeline::new();
        assert!(!timeline.dirty());
        timeline.record("code", "main.py", 0);
        assert!(timeline.dirty());
        timeline.report(1_000);
        assert!(!timeline.dirty());
        timeline.record("code", "main.py", 2_000);
        assert!(timeline.dirty());
    }
}
