use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};

use crate::model::{Confidence, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Human,
    Json,
    Sarif,
}

#[derive(Debug, Parser)]
#[command(
    name = "cargo-cancel-audit",
    version,
    about = "Deterministic static analyzer for Tokio cancellation safety in Rust"
)]
pub struct CliArgs {
    /// File or directory (workspace/crate) to audit.
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,

    /// Exit with code 1 when a finding has severity >= this threshold.
    #[arg(long, value_enum)]
    pub fail_on: Option<Severity>,

    /// Minimum confidence level to report.
    #[arg(long, value_enum)]
    pub min_confidence: Option<Confidence>,

    /// Minimum severity level to report (default: warning).
    #[arg(long, value_enum)]
    pub min_severity: Option<Severity>,

    /// Enable pedantic mode (defaults to --min-severity info --min-confidence low).
    #[arg(long)]
    pub pedantic: bool,

    /// Maximum transitive async fn call-graph depth (0 disables call-graph analysis).
    #[arg(long, default_value_t = 2)]
    pub max_depth: usize,

    /// Only report findings in Rust files changed relative to the given git ref (e.g. origin/main).
    #[arg(long, value_name = "REF")]
    pub git_diff: Option<String>,

    /// Path to a cancel-audit.toml configuration file.
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// Include #[cfg(test)] modules and #[test] / #[tokio::test] functions.
    #[arg(long)]
    pub include_tests: bool,

    /// Print all built-in and configured rules and exit.
    #[arg(long)]
    pub list_rules: bool,

    /// Explain a specific rule ID (e.g. CA001) and exit.
    #[arg(long, value_name = "RULE_ID")]
    pub explain: Option<String>,

    /// Suppress non-essential stderr warnings.
    #[arg(long, short)]
    pub quiet: bool,
}

pub fn parse_cli_args(args: impl IntoIterator<Item = OsString>) -> CliArgs {
    let mut list: Vec<OsString> = args.into_iter().collect();
    if list.len() > 1 && list[1] == "cancel-audit" {
        list.remove(1);
    }
    CliArgs::parse_from(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strips_cargo_subcommand_arg() {
        let with_sub = parse_cli_args([
            OsString::from("cargo-cancel-audit"),
            OsString::from("cancel-audit"),
            OsString::from("--format"),
            OsString::from("json"),
        ]);
        let direct = parse_cli_args([
            OsString::from("cargo-cancel-audit"),
            OsString::from("--format"),
            OsString::from("json"),
        ]);

        assert_eq!(with_sub.format, OutputFormat::Json);
        assert_eq!(direct.format, OutputFormat::Json);
        assert_eq!(with_sub.path, direct.path);
    }
}
