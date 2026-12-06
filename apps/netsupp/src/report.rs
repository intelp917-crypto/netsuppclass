//! The attendance report: who was in class, for how long, as a CSV the
//! institute can read in a spreadsheet.
//!
//! The rows come from the same `sessions` table the console writes, so the
//! report cannot disagree with the card. An open session is counted up to
//! `now_ms` instead of being dropped or guessed at.

use std::collections::BTreeMap;

use netsupp_store::SessionRecord;

/// One device's total in the report's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceReport {
    pub device_id: String,
    pub name: String,
    pub sessions: usize,
    pub minutes: i64,
}

/// Add up the sessions per device. The rows are sorted by name, then id, so
/// two reports of the same data are written the same way. A negative length
/// (a clock that went backwards) counts as zero minutes, not as minus.
pub fn summarize(sessions: &[SessionRecord], now_ms: i64) -> Vec<DeviceReport> {
    let mut totals: BTreeMap<(String, String), (usize, i64)> = BTreeMap::new();
    for session in sessions {
        let key = (session.name.clone(), session.device_id.clone());
        let minutes = session.minutes(now_ms).max(0);
        let total = totals.entry(key).or_insert((0, 0));
        total.0 += 1;
        total.1 += minutes;
    }
    let mut reports: Vec<DeviceReport> = totals
        .into_iter()
        .map(|((name, device_id), (sessions, minutes))| DeviceReport {
            device_id,
            name,
            sessions,
            minutes,
        })
        .collect();
    reports.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.device_id.cmp(&right.device_id))
    });
    reports
}

/// The CSV the report writes: a header and one row per device. A field with
/// a comma, a quote or a line break is quoted and its quotes doubled, so a
/// teacher's own punctuation cannot break the columns.
pub fn csv(reports: &[DeviceReport]) -> String {
    let mut out = String::from("device_id,name,sessions,minutes\n");
    for report in reports {
        out.push_str(&format!(
            "{},{},{},{}\n",
            field(&report.device_id),
            field(&report.name),
            report.sessions,
            report.minutes
        ));
    }
    out
}

fn field(text: &str) -> String {
    // Excel treats a cell that starts with one of these as a formula. The
    // name comes from the network, so a quoted comma is not enough: prefix a
    // literal apostrophe and quote the field.
    let dangerous = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let needs_quotes = dangerous || text.contains([',', '"', '\n', '\r']);
    let mut escaped = text.replace('"', "\"\"");
    if dangerous {
        escaped.insert(0, '\'');
    }
    if needs_quotes {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: i64, device: &str, name: &str, joined: i64, left: Option<i64>) -> SessionRecord {
        SessionRecord {
            id,
            device_id: device.to_string(),
            name: name.to_string(),
            joined_ms: joined,
            left_ms: left,
        }
    }

    #[test]
    fn two_devices_are_added_up_separately() {
        let sessions = vec![
            session(1, "bb", "بهنام", 0, Some(600_000)),
            session(2, "aa", "الف", 0, Some(1_200_000)),
            session(3, "bb", "بهنام", 1_000_000, Some(1_060_000)),
        ];
        let reports = summarize(&sessions, 0);
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].name, "الف");
        assert_eq!(reports[0].minutes, 20);
        assert_eq!(reports[0].sessions, 1);
        assert_eq!(reports[1].name, "بهنام");
        assert_eq!(reports[1].minutes, 11);
        assert_eq!(reports[1].sessions, 2);
    }

    #[test]
    fn an_open_session_is_counted_up_to_now() {
        let sessions = vec![session(1, "aa", "الف", 0, None)];
        let reports = summarize(&sessions, 90_000);
        assert_eq!(reports[0].minutes, 1);
        let backwards = vec![session(1, "aa", "الف", 90_000, Some(0))];
        assert_eq!(summarize(&backwards, 0)[0].minutes, 0);
    }

    #[test]
    fn a_comma_or_a_quote_is_quoted_in_the_csv() {
        let reports = vec![
            DeviceReport {
                device_id: "aa".to_string(),
                name: "کلاس, ۱۰۲".to_string(),
                sessions: 1,
                minutes: 3,
            },
            DeviceReport {
                device_id: "bb".to_string(),
                name: "نام \"دوم\"".to_string(),
                sessions: 2,
                minutes: 4,
            },
        ];
        let text = csv(&reports);
        assert!(text.starts_with("device_id,name,sessions,minutes\n"));
        assert!(text.contains("\"کلاس, ۱۰۲\",1,3"));
        assert!(text.contains("\"نام \"\"دوم\"\"\",2,4"));
        assert_eq!(text.lines().count(), 3);
    }

    #[test]
    fn a_formula_name_cannot_start_a_spreadsheet_formula() {
        let reports = vec![DeviceReport {
            device_id: "aa".to_string(),
            name: "=HYPERLINK(\"http://evil\")".to_string(),
            sessions: 1,
            minutes: 1,
        }];
        let text = csv(&reports);
        assert!(text.contains("\"'=HYPERLINK(\"\"http://evil\"\")\""));
    }
}
