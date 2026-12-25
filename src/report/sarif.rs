use std::collections::HashSet;
use std::io::{self, Write};

use serde::Serialize;

use crate::model::{Finding, Severity};
use crate::rules::RuleRegistry;

#[derive(Serialize)]
struct SarifLog<'a> {
    #[serde(rename = "$schema")]
    schema: &'a str,
    version: &'a str,
    runs: Vec<SarifRun<'a>>,
}

#[derive(Serialize)]
struct SarifRun<'a> {
    tool: SarifTool<'a>,
    results: Vec<SarifResult<'a>>,
}

#[derive(Serialize)]
struct SarifTool<'a> {
    driver: SarifDriver<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifDriver<'a> {
    name: &'a str,
    version: &'a str,
    information_uri: &'a str,
    rules: Vec<SarifRule<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRule<'a> {
    id: &'a str,
    name: &'a str,
    short_description: SarifMessage<'a>,
    full_description: SarifMessage<'a>,
    help: SarifMessage<'a>,
    #[serde(skip_serializing_if = "str::is_empty")]
    help_uri: &'a str,
    default_configuration: SarifDefaultConfig<'a>,
}

#[derive(Serialize)]
struct SarifDefaultConfig<'a> {
    level: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult<'a> {
    rule_id: &'a str,
    level: &'a str,
    message: SarifMessage<'a>,
    locations: Vec<SarifLocation>,
}

#[derive(Serialize)]
struct SarifMessage<'a> {
    text: String,
    #[serde(skip)]
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> SarifMessage<'a> {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            _marker: std::marker::PhantomData,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: SarifPhysicalLocation,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: SarifArtifactLocation,
    region: SarifRegion,
}

#[derive(Serialize)]
struct SarifArtifactLocation {
    uri: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: usize,
    start_column: usize,
    end_line: usize,
    end_column: usize,
}

fn severity_to_sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "note",
    }
}

pub fn render(
    findings: &[Finding],
    registry: &RuleRegistry,
    writer: &mut dyn Write,
) -> io::Result<()> {
    let triggered: HashSet<&str> = findings.iter().map(|f| f.rule_id.as_str()).collect();
    let rules: Vec<SarifRule<'_>> = registry
        .all()
        .iter()
        .filter(|r| triggered.is_empty() || triggered.contains(r.id.as_str()))
        .map(|r| SarifRule {
            id: &r.id,
            name: &r.symbol,
            short_description: SarifMessage::new(format!("{} cancellation safety", r.symbol)),
            full_description: SarifMessage::new(&r.message),
            help: SarifMessage::new(&r.suggested_fix),
            help_uri: &r.doc_url,
            default_configuration: SarifDefaultConfig {
                level: severity_to_sarif_level(r.default_severity),
            },
        })
        .collect();

    let results: Vec<SarifResult<'_>> = findings
        .iter()
        .map(|f| {
            let chain_note = if f.call_chain.is_empty() {
                String::new()
            } else {
                format!(" [call chain: {}]", f.call_chain.join(" -> "))
            };
            SarifResult {
                rule_id: &f.rule_id,
                level: severity_to_sarif_level(f.severity),
                message: SarifMessage::new(format!(
                    "{}{} (context: {}, confidence: {}). Help: {}",
                    f.message, chain_note, f.context, f.confidence, f.suggested_fix
                )),
                locations: vec![SarifLocation {
                    physical_location: SarifPhysicalLocation {
                        artifact_location: SarifArtifactLocation {
                            uri: f.span.file.to_string_lossy().replace('\\', "/"),
                        },
                        region: SarifRegion {
                            start_line: f.span.line.max(1),
                            start_column: f.span.col.max(1),
                            end_line: f.span.end_line.max(f.span.line.max(1)),
                            end_column: f.span.end_col.max(1),
                        },
                    },
                }],
            }
        })
        .collect();

    let log = SarifLog {
        schema: "https://json.schemastore.org/sarif-2.1.0.json",
        version: "2.1.0",
        runs: vec![SarifRun {
            tool: SarifTool {
                driver: SarifDriver {
                    name: "cargo-cancel-audit",
                    version: env!("CARGO_PKG_VERSION"),
                    information_uri: "https://docs.rs/tokio/latest/tokio/macro.select.html#cancellation-safety",
                    rules,
                },
            },
            results,
        }],
    };

    serde_json::to_writer_pretty(&mut *writer, &log).map_err(io::Error::other)?;
    writeln!(writer)
}
