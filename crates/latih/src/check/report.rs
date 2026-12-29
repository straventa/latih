//! The result of a run as text, JSON or JUnit XML.

use super::{Format, Scenario};
use serde_json::json;
use std::fmt::Write;

const NOTICE: &str = "TEST - NOT A PAYMENT";
const UNOFFICIAL: &str = "Unofficial test, not an ASPI or bank result.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Pass,
    Warn,
    Fail,
    NotChecked,
    Skipped,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Warn => "warning",
            Status::Fail => "FAIL",
            Status::NotChecked => "not checked",
            Status::Skipped => "skipped",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Status::Fail => "fail",
            Status::NotChecked => "not_checked",
            other => other.text(),
        }
    }
}

/// What a failed `paid` says besides its hint.
pub struct Called {
    pub url: String,
    /// Whether `latih explain` can help with the answer.
    pub explainable: bool,
    /// The command that explains the saved request.
    pub explain: Option<String>,
}

pub struct Row {
    pub advice: Option<&'static str>,
    pub called: Option<Called>,
    pub scenario: Scenario,
    pub status: Status,
    detail: String,
}

impl Row {
    pub fn new(scenario: Scenario, status: Status, detail: &str) -> Row {
        Row {
            advice: None,
            called: None,
            scenario,
            status,
            detail: detail.to_string(),
        }
    }

    fn hint(&self) -> Option<&'static str> {
        (self.status == Status::Fail).then(|| self.advice.unwrap_or(self.scenario.hint()))
    }

    /// The lines under the hint.
    fn more(&self) -> Vec<String> {
        let Some(called) = &self.called else {
            return Vec::new();
        };
        let mut lines = vec![format!("called: {}", called.url)];
        if let Some(command) = &called.explain {
            lines.push(format!("see why: {command}"));
        }
        lines
    }
}

fn count(rows: &[Row], status: Status) -> usize {
    rows.iter().filter(|r| r.status == status).count()
}

/// 1 if a check failed, else 2 if something was not checked, else 0.
pub fn exit_code(rows: &[Row]) -> u8 {
    if count(rows, Status::Fail) > 0 {
        1
    } else if count(rows, Status::NotChecked) > 0 {
        2
    } else {
        0
    }
}

/// The provider a run was shaped after.
pub struct Named {
    pub name: String,
    /// Said when `latih.toml` signs another way.
    pub note: Option<String>,
}

impl Named {
    fn unofficial(&self) -> String {
        unofficial_profile(&self.name)
    }
}

fn unofficial_profile(name: &str) -> String {
    format!(
        "Unofficial {name} callbacks, made from public documents; \
         not checked or certified by {name}."
    )
}

pub fn write(format: Format, product: &str, named: Option<&Named>, rows: &[Row]) -> String {
    match format {
        Format::Text => text(named, rows),
        Format::Json => json_report(product, named, rows),
        Format::Junit => junit(product, named, rows),
    }
}

fn text(named: Option<&Named>, rows: &[Row]) -> String {
    let mut out = String::new();
    if let Some(named) = named {
        let _ = writeln!(out, "provider: {}. {}", named.name, named.unofficial());
        if let Some(note) = &named.note {
            let _ = writeln!(out, "{note}");
        }
        out.push('\n');
    }
    for row in rows {
        let status = row.status.text();
        let name = row.scenario.name();
        let _ = writeln!(out, "  {status:<11}  {name:<17}  {}", row.detail);
        if let Some(hint) = row.hint() {
            let _ = writeln!(out, "{:15}{hint}", "");
        }
        for line in row.more() {
            let _ = writeln!(out, "{:15}{line}", "");
        }
    }
    let (failed, unchecked) = (count(rows, Status::Fail), count(rows, Status::NotChecked));
    let _ = writeln!(
        out,
        "\n{failed} failed, {unchecked} not checked. {UNOFFICIAL}\n{NOTICE}"
    );
    out
}

fn json_report(product: &str, named: Option<&Named>, rows: &[Row]) -> String {
    let results: Vec<_> = rows
        .iter()
        .map(|row| {
            let mut result = json!({
                "scenario": row.scenario.name(),
                "status": row.status.key(),
                "detail": row.detail,
                "hint": row.hint(),
            });
            if let Some(called) = &row.called {
                result["url"] = called.url.as_str().into();
                if let Some(command) = &called.explain {
                    result["explain"] = command.as_str().into();
                }
            }
            result
        })
        .collect();
    let mut report = json!({
        "notice": NOTICE,
        "about": UNOFFICIAL,
        "product": product,
        "failed": count(rows, Status::Fail),
        "not_checked": count(rows, Status::NotChecked),
        "results": results,
    });
    if let Some(named) = named {
        report["provider"] = named.name.as_str().into();
        report["provider_notice"] = named.unofficial().into();
        if let Some(note) = &named.note {
            report["provider_note"] = note.as_str().into();
        }
    }
    format!("{report:#}\n")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn junit(product: &str, named: Option<&Named>, rows: &[Row]) -> String {
    let skipped = count(rows, Status::NotChecked) + count(rows, Status::Skipped);
    let with = named.map_or(String::new(), |n| {
        // The note is said here too, as a report for machines has no other place.
        let note = n.note.as_deref().unwrap_or_default();
        format!(" {}: {} {note}", n.name, n.unofficial())
    });
    let with = escape(with.trim_end());
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuite name=\"latih check {product}{with} ({NOTICE})\" tests=\"{}\" failures=\"{}\" \
         skipped=\"{skipped}\">\n",
        rows.len(),
        count(rows, Status::Fail),
    );
    for row in rows {
        let _ = write!(
            out,
            "  <testcase classname=\"latih.{product}\" name=\"{}\">",
            row.scenario.name()
        );
        let detail = escape(&row.detail);
        let _ = match row.status {
            Status::Fail => {
                let mut hint = escape(row.hint().unwrap_or_default());
                for line in row.more() {
                    hint.push('\n');
                    hint.push_str(&escape(&line));
                }
                write!(out, "<failure message=\"{detail}\">{hint}</failure>")
            }
            Status::NotChecked => write!(out, "<skipped message=\"not checked: {detail}\"/>"),
            Status::Skipped => write!(out, "<skipped message=\"{detail}\"/>"),
            Status::Pass | Status::Warn => write!(out, "<system-out>{detail}</system-out>"),
        };
        out.push_str("</testcase>\n");
    }
    out.push_str("</testsuite>\n");
    out
}

/// One provider of `--provider all`.
pub struct Summary {
    name: &'static str,
    status: Status,
    detail: String,
}

impl Summary {
    pub fn not_checked(name: &'static str, detail: String) -> Summary {
        Summary {
            name,
            status: Status::NotChecked,
            detail,
        }
    }

    pub fn of(name: &'static str, rows: &[Row]) -> Summary {
        let status = match exit_code(rows) {
            0 => Status::Pass,
            1 => Status::Fail,
            _ => Status::NotChecked,
        };
        let named = |wanted: Status| {
            let found = rows.iter().filter(|r| r.status == wanted);
            found.map(|r| r.scenario.name()).collect::<Vec<_>>()
        };
        let passed = count(rows, Status::Pass);
        let mut detail = match status {
            Status::Fail => {
                let failed = named(Status::Fail);
                let why = if failed.contains(&Scenario::Paid.name()) {
                    format!("; run with --provider {name} to see why")
                } else {
                    String::new()
                };
                format!("failed: {}{why}", failed.join(", "))
            }
            Status::NotChecked => {
                format!("not checked: {}", named(Status::NotChecked).join(", "))
            }
            _ => format!(
                "{passed} scenarios passed, {} skipped",
                count(rows, Status::Skipped)
            ),
        };
        // A warning does not change the status, but is never counted as a pass.
        let warned = named(Status::Warn);
        if !warned.is_empty() {
            let _ = write!(detail, "; {} warnings: {}", warned.len(), warned.join(", "));
        }
        Summary {
            name,
            status,
            detail,
        }
    }
}

fn how_many(all: &[Summary], status: Status) -> usize {
    all.iter().filter(|s| s.status == status).count()
}

/// As `exit_code`: a failure outranks what was not checked.
pub fn exit_code_all(all: &[Summary]) -> u8 {
    if how_many(all, Status::Fail) > 0 {
        1
    } else if how_many(all, Status::NotChecked) > 0 {
        2
    } else {
        0
    }
}

const UNOFFICIAL_ALL: &str = "Unofficial provider callbacks, made from public documents; \
                              no provider checked or certified them.";

pub fn write_all(format: Format, product: &str, all: &[Summary], missing: &[&str]) -> String {
    let failed = how_many(all, Status::Fail);
    let unchecked = how_many(all, Status::NotChecked);
    match format {
        Format::Text => {
            let mut out = String::new();
            for one in all {
                let status = one.status.text();
                let _ = writeln!(out, "  {status:<11}  {:<9}  {}", one.name, one.detail);
            }
            if !missing.is_empty() {
                let _ = writeln!(out, "\nNo {product} callback: {}.", missing.join(", "));
            }
            let _ = writeln!(
                out,
                "\n{failed} providers failed, {unchecked} not checked. {UNOFFICIAL_ALL} \
                 {UNOFFICIAL}\n{NOTICE}"
            );
            out
        }
        Format::Json => {
            let results: Vec<_> = all
                .iter()
                .map(|one| {
                    json!({
                        "provider": one.name,
                        "provider_notice": unofficial_profile(one.name),
                        "status": one.status.key(),
                        "detail": one.detail,
                    })
                })
                .collect();
            let report = json!({
                "notice": NOTICE,
                "about": UNOFFICIAL,
                "product": product,
                "failed": failed,
                "not_checked": unchecked,
                "not_covered": missing,
                "providers": results,
            });
            format!("{report:#}\n")
        }
        Format::Junit => {
            let mut out = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <testsuite name=\"latih check {product}, all providers. {UNOFFICIAL_ALL} \
                 ({NOTICE})\" tests=\"{}\" failures=\"{failed}\" skipped=\"{unchecked}\">\n",
                all.len()
            );
            for one in all {
                let detail = escape(&one.detail);
                let inner = match one.status {
                    Status::Fail => format!("<failure message=\"{detail}\"/>"),
                    Status::NotChecked => format!("<skipped message=\"not checked: {detail}\"/>"),
                    _ => format!("<system-out>{detail}</system-out>"),
                };
                let _ = writeln!(
                    out,
                    "  <testcase classname=\"latih.{product}\" name=\"{}\">{inner}</testcase>",
                    one.name
                );
            }
            out.push_str("</testsuite>\n");
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_is_named_and_not_counted_as_a_pass() {
        let rows = [
            Row::new(Scenario::Paid, Status::Pass, ""),
            Row::new(Scenario::BadSignature, Status::Warn, ""),
            Row::new(Scenario::ForgedToken, Status::Skipped, ""),
        ];
        let summary = Summary::of("midtrans", &rows);
        assert_eq!(summary.status, Status::Pass);
        assert_eq!(
            summary.detail,
            "1 scenarios passed, 1 skipped; 1 warnings: bad-signature"
        );
        assert_eq!(exit_code_all(&[summary]), 0);
    }

    #[test]
    fn a_report_for_machines_tells_failed_from_not_checked() {
        let rows = [
            Row::new(Scenario::Paid, Status::Fail, "no"),
            Row::new(Scenario::Late, Status::NotChecked, "no route"),
            Row::new(Scenario::ForgedToken, Status::Skipped, "rsa"),
        ];
        let out = write(Format::Junit, "qris", None, &rows);
        assert!(
            out.contains("tests=\"3\" failures=\"1\" skipped=\"2\""),
            "{out}"
        );

        let all = [
            Summary::of("bca", &rows[..1]),
            Summary::of("doku", &rows[1..]),
            Summary::of("winpay", &[Row::new(Scenario::Paid, Status::Pass, "")]),
        ];
        assert_eq!(all[1].detail, "not checked: late");
        let out = write_all(Format::Junit, "qris", &all, &[]);
        assert!(out.contains("failures=\"1\" skipped=\"1\""), "{out}");
        assert!(out.contains("<failure message=\"failed: paid;"), "{out}");
        assert!(
            out.contains("<skipped message=\"not checked: not checked: late"),
            "{out}"
        );
        assert!(out.contains("<system-out>1 scenarios passed"), "{out}");
        let out = write_all(Format::Text, "va", &all, &["doku"]);
        assert!(out.contains("No va callback: doku."), "{out}");
        assert!(!write_all(Format::Text, "va", &all, &[]).contains("No va callback"));
    }
}
