pub mod callgraph;
pub mod scope;
pub mod suppression;
pub mod visitor;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::model::{Confidence, Finding, Severity};
use crate::rules::RuleRegistry;

#[derive(Debug, Clone)]
pub struct AnalyzeOptions {
    pub has_tokio_dep: bool,
    pub include_tests: bool,
    pub min_confidence: Confidence,
    pub min_severity: Severity,
    pub max_depth: usize,
    pub disabled_rules: HashSet<String>,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            has_tokio_dep: false,
            include_tests: false,
            min_confidence: Confidence::Medium,
            min_severity: Severity::Warning,
            max_depth: 2,
            disabled_rules: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileReport {
    pub findings: Vec<Finding>,
    pub parse_warnings: Vec<String>,
}

#[derive(Debug)]
pub struct ParsedFile {
    pub path: PathBuf,
    pub has_tokio_dep: bool,
    pub source: String,
    pub ast: Option<syn::File>,
    pub parse_error: Option<String>,
    pub imports: scope::FileImports,
    pub suppressions: suppression::SuppressionMap,
}

pub fn parse_file_for_audit(path: PathBuf, source: String, has_tokio_dep: bool) -> ParsedFile {
    let suppressions = suppression::SuppressionMap::from_source(&source);
    match syn::parse_file(&source) {
        Ok(ast) => {
            let imports = scope::FileImports::from_file(&ast);
            ParsedFile {
                path,
                has_tokio_dep,
                source,
                ast: Some(ast),
                parse_error: None,
                imports,
                suppressions,
            }
        }
        Err(err) => ParsedFile {
            path,
            has_tokio_dep,
            source,
            ast: None,
            parse_error: Some(err.to_string()),
            imports: scope::FileImports::default(),
            suppressions,
        },
    }
}

pub fn analyze_workspace_files(
    files: &[ParsedFile],
    registry: &RuleRegistry,
    options_fn: impl Fn(&ParsedFile) -> AnalyzeOptions,
) -> (Vec<Finding>, Vec<String>) {
    let any_callgraph = files.iter().any(|pf| options_fn(pf).max_depth > 0);
    let any_include_tests = files.iter().any(|pf| options_fn(pf).include_tests);
    let call_graph = if any_callgraph {
        Some(callgraph::CallGraph::build(
            files,
            registry,
            any_include_tests,
        ))
    } else {
        None
    };

    let mut all_findings = Vec::new();
    let mut all_warnings = Vec::new();

    for pf in files {
        let Some(ast) = &pf.ast else {
            if let Some(err) = &pf.parse_error {
                all_warnings.push(format!("{}: parse error: {err}", pf.path.display()));
            }
            continue;
        };
        let options = options_fn(pf);
        let cg = if options.max_depth > 0 {
            call_graph.as_ref()
        } else {
            None
        };

        let mut analyzer = visitor::CancelAuditVisitor::new(
            pf.path.clone(),
            &pf.source,
            registry,
            &options,
            pf.imports.clone(),
            pf.suppressions.clone(),
            cg,
        );
        syn::visit::visit_file(&mut analyzer, ast);
        all_findings.extend(analyzer.findings);
        all_warnings.extend(analyzer.parse_warnings);
    }

    all_findings.sort_by(|a, b| {
        a.span
            .file
            .cmp(&b.span.file)
            .then_with(|| a.span.line.cmp(&b.span.line))
            .then_with(|| a.span.col.cmp(&b.span.col))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    (all_findings, all_warnings)
}

pub fn analyze_source(
    path: &Path,
    source: &str,
    registry: &RuleRegistry,
    options: &AnalyzeOptions,
) -> FileReport {
    let pf = parse_file_for_audit(
        path.to_path_buf(),
        source.to_string(),
        options.has_tokio_dep,
    );
    let (findings, parse_warnings) = analyze_workspace_files(&[pf], registry, |_| options.clone());
    FileReport {
        findings,
        parse_warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AuditContext;

    fn analyze_fixture(name: &str, has_tokio_dep: bool) -> FileReport {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name);
        let source = std::fs::read_to_string(&path).expect("fixture should exist");
        let registry = RuleRegistry::default_builtin();
        let options = AnalyzeOptions {
            has_tokio_dep,
            include_tests: false,
            min_confidence: Confidence::Medium,
            min_severity: Severity::Warning,
            max_depth: 2,
            disabled_rules: HashSet::new(),
        };
        analyze_source(&path, &source, &registry, &options)
    }

    #[test]
    fn test_true_positives_fixture() {
        let report = analyze_fixture("true_positives.rs", true);
        assert!(
            report.parse_warnings.is_empty(),
            "unexpected parse warnings: {:?}",
            report.parse_warnings
        );

        let ids: HashSet<&str> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
        for expected in [
            "CA001", "CA002", "CA003", "CA004", "CA005", "CA006", "CA007", "CA008", "CA009",
            "CA010", "CA101", "CA201", "CA202", "CA203", "CA204",
        ] {
            assert!(
                ids.contains(expected),
                "expected rule {expected} in true_positives.rs, got {ids:?}"
            );
        }

        assert!(
            report
                .findings
                .iter()
                .any(|f| f.context == AuditContext::LoopSelectBranch),
            "expected at least one LoopSelectBranch finding"
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.context == AuditContext::TimeoutFuture),
            "expected at least one TimeoutFuture finding"
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.context == AuditContext::TryJoinBranch),
            "expected at least one TryJoinBranch finding"
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.context == AuditContext::FuturesSelectBranch),
            "expected at least one FuturesSelectBranch finding"
        );
    }

    #[test]
    fn test_true_negatives_fixture_has_zero_findings() {
        let report = analyze_fixture("true_negatives.rs", true);
        assert!(
            report.parse_warnings.is_empty(),
            "unexpected parse warnings: {:?}",
            report.parse_warnings
        );
        assert!(
            report.findings.is_empty(),
            "expected zero findings in true_negatives.rs, got: {:#?}",
            report.findings
        );
    }

    #[test]
    fn test_suppressions_fixture() {
        let report = analyze_fixture("suppressions.rs", true);
        assert!(
            report.parse_warnings.is_empty(),
            "unexpected parse warnings: {:?}",
            report.parse_warnings
        );
        // Only the unsuppressed CA005 and mismatched-suppression CA005 should remain.
        assert_eq!(
            report.findings.len(),
            2,
            "expected 2 remaining findings in suppressions.rs, got: {:#?}",
            report.findings
        );
        assert!(report.findings.iter().all(|f| f.rule_id == "CA005"));
    }

    #[test]
    fn test_non_tokio_code_filtered_by_default_confidence() {
        let source = r#"
            fn sync_like() {
                my_macro! {
                    _ = r.read_exact(&mut buf) => {}
                }
            }
        "#;
        let registry = RuleRegistry::default_builtin();
        let report = analyze_source(
            Path::new("non_tokio.rs"),
            source,
            &registry,
            &AnalyzeOptions::default(),
        );
        assert!(report.findings.is_empty());
        assert!(report.parse_warnings.is_empty());
    }

    #[test]
    fn test_parse_error_returns_warning_without_panic() {
        let registry = RuleRegistry::default_builtin();
        let report = analyze_source(
            Path::new("broken.rs"),
            "fn broken( {{{",
            &registry,
            &AnalyzeOptions::default(),
        );
        assert!(report.findings.is_empty());
        assert_eq!(report.parse_warnings.len(), 1);
    }

    #[test]
    fn test_oneshot_fairness_is_info_and_filtered_by_default() {
        let source = r#"
            use tokio::sync::{Mutex, Notify};

            pub async fn one_shot(notify: &Notify, mutex: &Mutex<i32>) {
                tokio::select! {
                    _ = notify.notified() => {}
                    _ = mutex.lock() => {}
                }
            }
        "#;
        let registry = RuleRegistry::default_builtin();

        // Default min_severity = Warning hides one-shot fairness info findings.
        let default_opts = AnalyzeOptions {
            has_tokio_dep: true,
            ..AnalyzeOptions::default()
        };
        let default_report =
            analyze_source(Path::new("oneshot.rs"), source, &registry, &default_opts);
        assert!(
            default_report.findings.is_empty(),
            "expected one-shot fairness to be hidden at default min_severity, got: {:#?}",
            default_report.findings
        );

        // min_severity = Info surfaces them with Severity::Info.
        let info_opts = AnalyzeOptions {
            has_tokio_dep: true,
            min_severity: Severity::Info,
            ..AnalyzeOptions::default()
        };
        let info_report = analyze_source(Path::new("oneshot.rs"), source, &registry, &info_opts);
        assert_eq!(info_report.findings.len(), 2);
        assert!(
            info_report
                .findings
                .iter()
                .all(|f| f.severity == Severity::Info)
        );
    }
}
