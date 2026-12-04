//! «گزارش درس» — the file a teacher can hand over after a lesson (M1).
//!
//! The report is built by the console from what it already knows: the lesson row,
//! the event timeline, the health of every device, the assignment ranking and
//! the banned-program violations. It is plain HTML (Persian, right to left, with
//! the console's own font) so the browser fetches nothing, and a CSV with a BOM
//! so Excel reads the Persian text correctly.

use netsupp_core::persian;

/// One machine as the report lists it.
pub struct DeviceReport {
    pub name: String,
    pub student: String,
    /// «آماده» / «هشدار» / «ایراد».
    pub state: String,
    pub reasons: Vec<String>,
    /// «پایتون، GCC» or «—».
    pub toolchains: String,
    /// «winword — ۱۲ دقیقه» lines, most recent first.
    pub top: Vec<String>,
}

pub struct ReportData {
    pub title: String,
    pub note: String,
    /// The lesson day, `۱۴۰۵/۰۹/۱۴`.
    pub date: String,
    /// Start time as an offset from the start, `۰:۰۰`.
    pub started: String,
    pub duration: String,
    /// The lesson is still running.
    pub open: bool,
    pub devices: Vec<DeviceReport>,
    /// «۱. LAB-01 (علی) — ۰۴:۱۲»
    pub ranking: Vec<String>,
    /// «LAB-01 — winword — بسته شد»
    pub violations: Vec<String>,
    /// `(offset, kind, detail)`, oldest first.
    pub events: Vec<(String, String, String)>,
    /// «تمرین حلقه — پایان یافته» or «—».
    pub assignment: Option<String>,
    /// «آماده ۳ · هشدار ۱ · ایراد ۰»
    pub readiness: (usize, usize, usize),
    pub expected_version: String,
}

/// The Persian label of one lesson event kind.
pub fn event_fa(kind: &str) -> String {
    let label = match kind {
        "lesson_started" => "شروع درس",
        "lesson_closed" => "پایان درس",
        "device_joined" => "ورود دستگاه",
        "assignment_started" => "شروع تکلیف",
        "assignment_submitted" => "تحویل تکلیف",
        "assignment_closed" => "پایان تکلیف",
        "policy_violation" => "تخلف برنامه",
        "policy_applied" => "اعمال سیاست",
        "broadcast_started" => "شروع پخش",
        "broadcast_closed" => "پایان پخش",
        "lock_class" => "قفل کلاس",
        "unlock_class" => "رفع قفل",
        "file_collected" => "جمع‌آوری فایل",
        other => other,
    };
    label.to_string()
}

/// `offset` from the start in milliseconds as `۰:۰۲` or `۱:۰۵:۰۳`.
pub fn offset_fa(ms: i64) -> String {
    let seconds = (ms.max(0) / 1000) as u64;
    let text = if seconds >= 3_600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3_600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    persian::to_persian_digits(&text)
}

/// `۱۴۰۵/۰۹/۱۴` for an instant in milliseconds.
pub fn date_fa(ms: i64) -> String {
    netsupp_core::jalali::from_unix_seconds(ms / 1000).format_fa_numeric()
}

impl ReportData {
    pub fn readiness_line(&self) -> String {
        let (ready, warn, error) = self.readiness;
        persian::to_persian_digits(&format!("آماده {ready} · هشدار {warn} · ایراد {error}"))
    }

    pub fn html(&self) -> String {
        let mut body = String::new();
        body.push_str(&format!(
            "<section class=\"headline\"><h1>{}</h1><p class=\"muted\">{}</p></section>",
            escape(&self.title),
            if self.note.is_empty() {
                String::new()
            } else {
                escape(&self.note)
            }
        ));
        let mut kpis = String::from("<section class=\"kpis\">");
        kpis.push_str(&kpi("روز", &self.date));
        kpis.push_str(&kpi("شروع", &self.started));
        kpis.push_str(&kpi("مدت", &self.duration));
        kpis.push_str(&kpi(
            "وضعیت",
            if self.open { "در جریان" } else { "پایان یافته" },
        ));
        kpis.push_str(&kpi("آمادگی", &self.readiness_line()));
        kpis.push_str(&kpi(
            "تکلیف",
            self.assignment.as_deref().unwrap_or("—"),
        ));
        kpis.push_str(&kpi("نسخهٔ کنسول", &self.expected_version));
        kpis.push_str("</section>");
        body.push_str(&kpis);
        body.push_str("<section class=\"grid\">");
        body.push_str(&table(
            "دستگاه‌ها",
            &["رایانه", "دانشجو", "آمادگی", "ابزارها", "فعالیت", "دلیل"],
            self.devices
                .iter()
                .map(|device| {
                    vec![
                        escape(&device.name),
                        escape(&device.student),
                        escape(&device.state),
                        escape(&device.toolchains),
                        escape(&device.top.join(" / ")),
                        escape(&device.reasons.join("، ")),
                    ]
                })
                .collect(),
        ));
        body.push_str(&list("رتبه‌بندی تکلیف", &self.ranking));
        body.push_str(&list("تخلف‌های برنامه", &self.violations));
        body.push_str(&table(
            "نوار زمانی",
            &["از شروع", "رویداد", "جزئیات"],
            self.events
                .iter()
                .map(|(at, kind, detail)| vec![escape(at), escape(kind), escape(detail)])
                .collect(),
        ));
        body.push_str("</section><footer class=\"muted\">ساختهٔ کنسول نت‌ساپ کلاس — برای بایگانی یا چاپ</footer>");
        format!(
            "<!doctype html><html lang=\"fa\" dir=\"rtl\"><head><meta charset=\"utf-8\">\
             <title>{title}</title><style>{style}</style></head><body>{body}</body></html>",
            title = escape(&self.title),
            style = STYLE,
        )
    }

    /// One table for a spreadsheet: a BOM, Persian text and quoted fields.
    pub fn csv(&self) -> String {
        let mut out = String::from("\u{feff}");
        out.push_str("بخش,زمان,دستگاه,جزئیات\n");
        out.push_str(&format!(
            "درس,{},{},{}\n",
            csv_field(&self.date),
            csv_field(&self.title),
            csv_field(&format!(
                "{} — {} — {}",
                self.started,
                self.duration,
                if self.open { "در جریان" } else { "پایان یافته" }
            ))
        ));
        out.push_str(&format!(
            "آمادگی,,,{}\n",
            csv_field(&self.readiness_line())
        ));
        if let Some(assignment) = &self.assignment {
            out.push_str(&format!("تکلیف,,,{}\n", csv_field(assignment)));
        }
        for device in &self.devices {
            out.push_str(&format!(
                "دستگاه,{},{},{}\n",
                csv_field(&device.name),
                csv_field(&device.student),
                csv_field(&format!(
                    "{} — {} — {}",
                    device.state,
                    device.reasons.join("، "),
                    device.toolchains
                ))
            ));
        }
        for place in &self.ranking {
            out.push_str(&format!("رتبه,,,{}\n", csv_field(place)));
        }
        for violation in &self.violations {
            out.push_str(&format!("تخلف,,,{}\n", csv_field(violation)));
        }
        for (at, kind, detail) in &self.events {
            out.push_str(&format!(
                "رویداد,{},{},{}\n",
                csv_field(at),
                csv_field(kind),
                csv_field(detail)
            ));
        }
        out
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csv_field(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn kpi(label: &str, value: &str) -> String {
    format!(
        "<span><b>{}</b><i>{}</i></span>",
        escape(value),
        escape(label)
    )
}

fn table(title: &str, columns: &[&str], rows: Vec<Vec<String>>) -> String {
    let mut out = format!("<article class=\"card\"><h2>{}</h2><table>", escape(title));
    out.push_str("<tr>");
    for column in columns {
        out.push_str(&format!("<th>{}</th>", escape(column)));
    }
    out.push_str("</tr>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{cell}</td>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table></article>");
    out
}

fn list(title: &str, rows: &[String]) -> String {
    let mut out = format!("<article class=\"card\"><h2>{}</h2>", escape(title));
    if rows.is_empty() {
        out.push_str("<p class=\"muted\">چیزی ثبت نشده است.</p>");
    } else {
        out.push_str("<ol>");
        for row in rows {
            out.push_str(&format!("<li>{}</li>", escape(row)));
        }
        out.push_str("</ol>");
    }
    out.push_str("</article>");
    out
}

const STYLE: &str = r#"
@font-face{font-family:Vazirmatn;src:url('/assets/fonts/Vazirmatn-Regular.woff2') format('woff2')}
body{font-family:Vazirmatn,'Segoe UI',sans-serif;margin:24px;color:#111827;background:#fff}
h1{margin:0 0 4px;font-size:26px}
h2{font-size:15px;margin:0 0 10px;color:#374151}
.muted{color:#6b7280;font-size:12px}
.headline{margin-bottom:16px}
.kpis{display:flex;flex-wrap:wrap;gap:12px;margin-bottom:18px}
.kpis span{display:flex;flex-direction:column;border:1px solid #e5e7eb;border-radius:10px;padding:8px 12px;min-width:104px}
.kpis b{font-size:15px}
.kpis i{font-style:normal;color:#6b7280;font-size:11px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:14px}
.card{border:1px solid #e5e7eb;border-radius:12px;padding:12px;break-inside:avoid}
table{width:100%;border-collapse:collapse;font-size:12px}
th,td{text-align:right;padding:6px 8px;border-bottom:1px solid #f3f4f6;vertical-align:top}
th{color:#6b7280;font-weight:500}
ol{margin:0;padding-inline-start:18px;font-size:12.5px;line-height:1.9}
footer{margin-top:20px;border-top:1px solid #e5e7eb;padding-top:8px}
@media print{body{margin:10mm}.card{page-break-inside:avoid}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> ReportData {
        ReportData {
            title: "شبکه — درس اول".into(),
            note: "تمرین سوکت".into(),
            date: date_fa(1_764_000_000_000),
            started: offset_fa(0),
            duration: "۱ ساعت و ۳۰ دقیقه".into(),
            open: false,
            devices: vec![DeviceReport {
                name: "LAB-01".into(),
                student: "علی".into(),
                state: "آماده".into(),
                reasons: vec!["همه‌چیز مرتب است".into()],
                toolchains: "پایتون، GCC".into(),
                top: vec!["winword — ۱۲ دقیقه".into()],
            }],
            ranking: vec!["۱. LAB-01 (علی) — ۰۴:۱۲".into()],
            violations: vec!["LAB-02 — ping — بسته شد".into()],
            events: vec![(
                offset_fa(120_000),
                event_fa("assignment_submitted"),
                "LAB-01 — رتبهٔ ۱".into(),
            )],
            assignment: Some("تمرین حلقه — پایان یافته".into()),
            readiness: (3, 1, 0),
            expected_version: "1.18.0".into(),
        }
    }

    #[test]
    fn the_html_escapes_text_and_carries_the_facts() {
        let mut data = report();
        data.title = "درس <script>alert(1)</script>".into();
        let html = data.html();
        assert!(!html.contains("<script>"), "the title must be escaped");
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("LAB-01"));
        assert!(html.contains("۱. LAB-01 (علی) — ۰۴:۱۲"));
        assert!(html.contains("dir=\"rtl\""));
        assert!(html.contains("آماده ۳ · هشدار ۱ · ایراد ۰"));
    }

    #[test]
    fn the_csv_starts_with_a_bom_and_quotes_commas() {
        let csv = report().csv();
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("بخش,زمان,دستگاه,جزئیات"));
        assert!(csv.contains("رتبه,,,۱. LAB-01 (علی) — ۰۴:۱۲"), "{csv}");
        let quoted = ReportData {
            title: "درس, اول".into(),
            ..report()
        };
        assert!(quoted.csv().contains("\"درس, اول\""), "a comma must be quoted");
    }

    #[test]
    fn the_offsets_are_persian_and_readable() {
        assert_eq!(offset_fa(0), "۰:۰۰");
        assert_eq!(offset_fa(62_000), "۱:۰۲");
        assert_eq!(offset_fa(3_723_000), "۱:۰۲:۰۳");
        assert_eq!(event_fa("assignment_submitted"), "تحویل تکلیف");
    }

    #[test]
    fn an_empty_ranking_says_so_instead_of_an_empty_list() {
        let data = ReportData {
            ranking: Vec::new(),
            ..report()
        };
        assert!(data.html().contains("چیزی ثبت نشده است"));
    }
}
