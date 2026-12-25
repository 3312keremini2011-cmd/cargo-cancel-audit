use std::collections::HashMap;
use std::io::{self, Write};
use std::path::PathBuf;

use ariadne::{Color, Label, Report, ReportKind, Source};

use crate::model::{Finding, Severity};
use crate::report::AuditSummary;

pub fn render(
    findings: &[Finding],
    summary: &AuditSummary,
    writer: &mut dyn Write,
) -> io::Result<()> {
    let mut cache: HashMap<PathBuf, String> = HashMap::new();

    for finding in findings {
        let source_text = cache
            .entry(finding.span.file.clone())
            .or_insert_with(|| std::fs::read_to_string(&finding.span.file).unwrap_or_default());

        let file_id = finding.span.file.display().to_string();
        let kind = match finding.severity {
            Severity::Error => ReportKind::Error,
            Severity::Warning => ReportKind::Warning,
            Severity::Info => ReportKind::Advice,
        };
        let color = match finding.severity {
            Severity::Error => Color::Red,
            Severity::Warning => Color::Yellow,
            Severity::Info => Color::Cyan,
        };

        let char_len = source_text.chars().count();
        let start =
            line_col_to_char_offset(source_text, finding.span.line, finding.span.col).min(char_len);
        let mut end =
            line_col_to_char_offset(source_text, finding.span.end_line, finding.span.end_col)
                .min(char_len);
        if end <= start && start < char_len {
            end = start + 1;
        }

        let title = format!(
            "{} ({}, {} confidence)",
            finding.message, finding.context, finding.confidence
        );

        let mut builder = Report::build(kind, (file_id.clone(), start..end))
            .with_code(&finding.rule_id)
            .with_message(title);

        if !source_text.is_empty() {
            builder = builder.with_label(
                Label::new((file_id.clone(), start..end))
                    .with_message(format!("{} in `{}`", finding.symbol, finding.context))
                    .with_color(color),
            );
        }

        if !finding.suggested_fix.is_empty() {
            builder = builder.with_help(&finding.suggested_fix);
        }
        if !finding.call_chain.is_empty() {
            builder = builder.with_note(format!("call chain: {}", finding.call_chain.join(" -> ")));
        }
        if !finding.doc_url.is_empty() {
            builder = builder.with_note(format!("docs: {}", finding.doc_url));
        }

        let report = builder.finish();
        let mut buf = Vec::new();
        if report
            .write((file_id, Source::from(source_text.as_str())), &mut buf)
            .is_ok()
        {
            writer.write_all(&buf)?;
        } else {
            writeln!(
                writer,
                "{}:{}:{}: {} [{}] ({}) {}",
                finding.span.file.display(),
                finding.span.line,
                finding.span.col,
                finding.severity,
                finding.rule_id,
                finding.context,
                finding.message
            )?;
        }
    }

    writeln!(
        writer,
        "Scanned {} files: {} error(s), {} warning(s), {} info(s)",
        summary.files_scanned, summary.errors, summary.warnings, summary.infos
    )
}

/// Converts a 1-based `(line, col)` position into a 0-based character offset
/// matching `ariadne` 0.5's `Span` contract.
pub(crate) fn line_col_to_char_offset(source: &str, line: usize, col: usize) -> usize {
    let target_line = line.max(1);
    let target_col = col.max(1);

    let mut cur_line = 1usize;
    let mut cur_col = 1usize;
    let mut char_idx = 0usize;

    for ch in source.chars() {
        if cur_line == target_line && cur_col == target_col {
            return char_idx;
        }
        if ch == '\n' {
            if cur_line == target_line {
                return char_idx;
            }
            cur_line += 1;
            cur_col = 1;
        } else {
            cur_col += 1;
        }
        char_idx += 1;
    }

    char_idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_line_col_to_char_offset_handles_utf8_and_bounds() {
        let src = "let s = \"çğı\";\nfoo();\n";
        // Line 2, col 1 starts right after the first newline (15 chars: `let s = "çğı";\n`)
        assert_eq!(line_col_to_char_offset(src, 2, 1), 15);
        assert_eq!(line_col_to_char_offset(src, 2, 4), 18);
        assert_eq!(line_col_to_char_offset(src, 99, 99), src.chars().count());
    }
}
