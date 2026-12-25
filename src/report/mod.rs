pub mod human;
pub mod json;
pub mod sarif;

use std::io::{self, Write};

use serde::Serialize;

use crate::cli::OutputFormat;
use crate::model::{Finding, Severity};
use crate::rules::RuleRegistry;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AuditSummary {
    pub files_scanned: usize,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    pub parse_warnings: usize,
}

impl AuditSummary {
    pub fn from_results(files_scanned: usize, findings: &[Finding], parse_warnings: usize) -> Self {
        let mut errors = 0;
        let mut warnings = 0;
        let mut infos = 0;
        for f in findings {
            match f.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                Severity::Info => infos += 1,
            }
        }
        Self {
            files_scanned,
            errors,
            warnings,
            infos,
            parse_warnings,
        }
    }
}

pub fn render_report(
    format: OutputFormat,
    findings: &[Finding],
    summary: &AuditSummary,
    registry: &RuleRegistry,
    writer: &mut dyn Write,
) -> io::Result<()> {
    match format {
        OutputFormat::Human => human::render(findings, summary, writer),
        OutputFormat::Json => json::render(findings, summary, writer),
        OutputFormat::Sarif => sarif::render(findings, registry, writer),
    }
}
