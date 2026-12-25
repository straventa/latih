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

pub struct Row {
    pub scenario: Scenario,
    pub status: Status,
    detail: String,
}

impl Row {
    pub fn new(scenario: Scenario, status: Status, detail: &str) -> Row {
        Row {
            scenario,
            status,
            detail: detail.to_string(),
        }
    }

    fn hint(&self) -> Option<&'static str> {
        (self.status == Status::Fail).then(|| self.scenario.hint())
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

pub fn write(format: Format, product: &str, rows: &[Row]) -> String {
    match format {
        Format::Text => text(rows),
        Format::Json => json_report(product, rows),
        Format::Junit => junit(product, rows),
    }
}

fn text(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        let status = row.status.text();
        let name = row.scenario.name();
        let _ = writeln!(out, "  {status:<11}  {name:<17}  {}", row.detail);
        if let Some(hint) = row.hint() {
            let _ = writeln!(out, "{:15}{hint}", "");
        }
    }
    let (failed, unchecked) = (count(rows, Status::Fail), count(rows, Status::NotChecked));
    let _ = writeln!(
        out,
        "\n{failed} failed, {unchecked} not checked. {UNOFFICIAL}\n{NOTICE}"
    );
    out
}

fn json_report(product: &str, rows: &[Row]) -> String {
    let results: Vec<_> = rows
        .iter()
        .map(|row| {
            json!({
                "scenario": row.scenario.name(),
                "status": row.status.key(),
                "detail": row.detail,
                "hint": row.hint(),
            })
        })
        .collect();
    let report = json!({
        "notice": NOTICE,
        "about": UNOFFICIAL,
        "product": product,
        "failed": count(rows, Status::Fail),
        "not_checked": count(rows, Status::NotChecked),
        "results": results,
    });
    format!("{report:#}\n")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn junit(product: &str, rows: &[Row]) -> String {
    let skipped = count(rows, Status::NotChecked) + count(rows, Status::Skipped);
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuite name=\"latih check {product} ({NOTICE})\" tests=\"{}\" failures=\"{}\" \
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
                let hint = escape(row.hint().unwrap_or_default());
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
