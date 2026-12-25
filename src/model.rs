use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Severity::Info => write!(f, "info"),
            Severity::Warning => write!(f, "warning"),
            Severity::Error => write!(f, "error"),
        }
    }
}

impl FromStr for Severity {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "info" => Ok(Severity::Info),
            "warning" | "warn" => Ok(Severity::Warning),
            "error" => Ok(Severity::Error),
            other => Err(format!(
                "invalid severity '{other}' (expected info, warning, or error)"
            )),
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Confidence::Low => write!(f, "low"),
            Confidence::Medium => write!(f, "medium"),
            Confidence::High => write!(f, "high"),
        }
    }
}

impl FromStr for Confidence {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Confidence::Low),
            "medium" => Ok(Confidence::Medium),
            "high" => Ok(Confidence::High),
            other => Err(format!(
                "invalid confidence '{other}' (expected low, medium, or high)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleCategory {
    DataLoss,
    PartialProgress,
    Fairness,
}

impl fmt::Display for RuleCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuleCategory::DataLoss => write!(f, "data-loss"),
            RuleCategory::PartialProgress => write!(f, "partial-progress"),
            RuleCategory::Fairness => write!(f, "fairness"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditContext {
    SelectBranch,
    LoopSelectBranch,
    FuturesSelectBranch,
    LoopFuturesSelectBranch,
    TryJoinBranch,
    TimeoutFuture,
}

impl fmt::Display for AuditContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditContext::SelectBranch => write!(f, "select!"),
            AuditContext::LoopSelectBranch => write!(f, "loop {{ select! }}"),
            AuditContext::FuturesSelectBranch => write!(f, "futures::select!"),
            AuditContext::LoopFuturesSelectBranch => write!(f, "loop {{ futures::select! }}"),
            AuditContext::TryJoinBranch => write!(f, "try_join!"),
            AuditContext::TimeoutFuture => write!(f, "timeout"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    Method,
    FreeFn,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceSpan {
    pub file: PathBuf,
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

impl SourceSpan {
    pub fn from_proc_macro_span(file: PathBuf, span: proc_macro2::Span) -> Self {
        let start = span.start();
        let end = span.end();
        let line = start.line.max(1);
        let col = start.column + 1;
        let end_line = end.line.max(line);
        let end_col = if end_line == line {
            (end.column + 1).max(col)
        } else {
            end.column + 1
        };
        Self {
            file,
            line,
            col,
            end_line,
            end_col,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSignature {
    pub name: String,
    pub arity: usize,
}

impl MethodSignature {
    pub fn new(name: impl Into<String>, arity: usize) -> Self {
        Self {
            name: name.into(),
            arity,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEntry {
    pub id: String,
    pub symbol: String,
    pub signatures: Vec<MethodSignature>,
    pub call_kind: CallKind,
    pub category: RuleCategory,
    pub default_severity: Severity,
    pub message: String,
    pub suggested_fix: String,
    pub doc_url: String,
}

impl RuleEntry {
    pub fn matches(&self, call_kind: CallKind, name: &str, arity: usize) -> bool {
        self.call_kind == call_kind
            && self
                .signatures
                .iter()
                .any(|sig| sig.name == name && sig.arity == arity)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    pub id: String,
    pub symbol: String,
    #[serde(default)]
    pub match_names: Vec<String>,
    #[serde(default = "default_call_kind")]
    pub call_kind: CallKind,
    #[serde(default)]
    pub arity: Vec<usize>,
    #[serde(default = "default_category")]
    pub category: RuleCategory,
    #[serde(default = "default_severity")]
    pub severity: Severity,
    pub message: String,
    #[serde(default)]
    pub suggested_fix: String,
    #[serde(default)]
    pub doc_url: String,
}

fn default_call_kind() -> CallKind {
    CallKind::Method
}

fn default_category() -> RuleCategory {
    RuleCategory::DataLoss
}

fn default_severity() -> Severity {
    Severity::Warning
}

impl CustomRule {
    pub fn into_rule_entry(self) -> RuleEntry {
        let mut signatures = Vec::new();
        for name in self.match_names {
            for &arity in &self.arity {
                signatures.push(MethodSignature::new(name.clone(), arity));
            }
        }
        RuleEntry {
            id: self.id,
            symbol: self.symbol,
            signatures,
            call_kind: self.call_kind,
            category: self.category,
            default_severity: self.severity,
            message: self.message,
            suggested_fix: self.suggested_fix,
            doc_url: self.doc_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule_id: String,
    pub symbol: String,
    pub category: RuleCategory,
    pub severity: Severity,
    pub confidence: Confidence,
    pub context: AuditContext,
    pub span: SourceSpan,
    pub snippet: String,
    pub message: String,
    pub suggested_fix: String,
    pub doc_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub call_chain: Vec<String>,
}

#[derive(Debug, Error)]
pub enum AuditError {
    #[error("I/O error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("configuration error in {path}: {message}")]
    Config { path: PathBuf, message: String },

    #[error("metadata error: {0}")]
    Metadata(String),

    #[error("report error: {0}")]
    Report(#[from] std::io::Error),
}
