use std::io::{self, Write};

use serde::Serialize;

use crate::model::Finding;
use crate::report::AuditSummary;

#[derive(Serialize)]
struct ToolInfo<'a> {
    name: &'a str,
    version: &'a str,
}

#[derive(Serialize)]
struct JsonReport<'a> {
    schema_version: u32,
    tool: ToolInfo<'a>,
    summary: &'a AuditSummary,
    findings: &'a [Finding],
}

pub fn render(
    findings: &[Finding],
    summary: &AuditSummary,
    writer: &mut dyn Write,
) -> io::Result<()> {
    let payload = JsonReport {
        schema_version: 1,
        tool: ToolInfo {
            name: "cargo-cancel-audit",
            version: env!("CARGO_PKG_VERSION"),
        },
        summary,
        findings,
    };

    serde_json::to_writer_pretty(&mut *writer, &payload).map_err(io::Error::other)?;
    writeln!(writer)
}
