use std::collections::HashSet;
use std::io;
use std::process::ExitCode;

use cargo_cancel_audit::analyzer::{AnalyzeOptions, analyze_workspace_files, parse_file_for_audit};
use cargo_cancel_audit::cli::parse_cli_args;
use cargo_cancel_audit::config::Config;
use cargo_cancel_audit::model::{Confidence, Severity};
use cargo_cancel_audit::report::{AuditSummary, render_report};
use cargo_cancel_audit::rules::RuleRegistry;
use cargo_cancel_audit::workspace::{collect_git_diff_files, discover_targets};

fn run() -> Result<ExitCode, String> {
    let args = parse_cli_args(std::env::args_os());
    let config = Config::load(args.config.as_deref(), &args.path).map_err(|e| e.to_string())?;
    let registry = RuleRegistry::with_extra_rules(config.extra_rules);

    if args.list_rules {
        for rule in registry.all() {
            println!(
                "{:<6} {:<8} {:<16} {}",
                rule.id, rule.default_severity, rule.category, rule.symbol
            );
        }
        return Ok(ExitCode::SUCCESS);
    }

    if let Some(rule_id) = &args.explain {
        let Some(rule) = registry.get(rule_id) else {
            return Err(format!("unknown rule ID: {rule_id}"));
        };
        println!("{} ({})", rule.id, rule.symbol);
        println!("Category: {}", rule.category);
        println!("Severity: {}", rule.default_severity);
        println!("\n{}", rule.message);
        println!("\nSuggested fix:\n  {}", rule.suggested_fix);
        if !rule.doc_url.is_empty() {
            println!("\nDocs:\n  {}", rule.doc_url);
        }
        return Ok(ExitCode::SUCCESS);
    }

    let fail_on = args.fail_on.or(config.fail_on).unwrap_or(Severity::Error);
    let default_min_confidence = if args.pedantic {
        Confidence::Low
    } else {
        Confidence::Medium
    };
    let default_min_severity = if args.pedantic {
        Severity::Info
    } else {
        Severity::Warning
    };
    let min_confidence = args
        .min_confidence
        .or(config.min_confidence)
        .unwrap_or(default_min_confidence);
    let min_severity = args
        .min_severity
        .or(config.min_severity)
        .unwrap_or(default_min_severity);
    let max_depth = config.max_depth.unwrap_or(args.max_depth);
    let disabled_rules: HashSet<String> = config
        .disabled_rules
        .into_iter()
        .map(|s| s.to_ascii_uppercase())
        .collect();

    let changed_files = match &args.git_diff {
        Some(git_ref) => {
            Some(collect_git_diff_files(&args.path, git_ref).map_err(|e| e.to_string())?)
        }
        None => None,
    };

    let targets = discover_targets(&args.path, &config.ignore_paths, args.include_tests)
        .map_err(|e| e.to_string())?;

    let mut parsed_files = Vec::with_capacity(targets.len());
    let mut read_warnings = Vec::new();

    for target in &targets {
        let source = match std::fs::read_to_string(&target.path) {
            Ok(s) => s,
            Err(err) => {
                read_warnings.push(format!("{}: read error: {err}", target.path.display()));
                continue;
            }
        };
        parsed_files.push(parse_file_for_audit(
            target.path.clone(),
            source,
            target.has_tokio_dep,
        ));
    }

    let (mut all_findings, mut parse_warnings) =
        analyze_workspace_files(&parsed_files, &registry, |pf| AnalyzeOptions {
            has_tokio_dep: pf.has_tokio_dep,
            include_tests: args.include_tests,
            min_confidence,
            min_severity,
            max_depth,
            disabled_rules: disabled_rules.clone(),
        });
    read_warnings.append(&mut parse_warnings);

    let files_scanned = if let Some(changed) = &changed_files {
        all_findings.retain(|f| {
            let canon = f
                .span
                .file
                .canonicalize()
                .unwrap_or_else(|_| f.span.file.clone());
            changed.contains(&canon)
        });
        targets
            .iter()
            .filter(|t| {
                let canon = t.path.canonicalize().unwrap_or_else(|_| t.path.clone());
                changed.contains(&canon)
            })
            .count()
    } else {
        targets.len()
    };

    if !args.quiet {
        for warn in &read_warnings {
            eprintln!("warning: {warn}");
        }
    }

    let summary = AuditSummary::from_results(files_scanned, &all_findings, read_warnings.len());
    let mut stdout = io::stdout().lock();
    render_report(args.format, &all_findings, &summary, &registry, &mut stdout)
        .map_err(|e| e.to_string())?;

    if all_findings.iter().any(|f| f.severity >= fail_on) {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::from(2)
        }
    }
}
