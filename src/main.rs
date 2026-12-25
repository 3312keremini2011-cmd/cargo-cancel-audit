use std::collections::HashSet;
use std::io::{self, Write};
use std::process::ExitCode;

use cargo_cancel_audit::analyzer::{AnalyzeOptions, analyze_source};
use cargo_cancel_audit::cli::{OutputFormat, parse_cli_args};
use cargo_cancel_audit::config::Config;
use cargo_cancel_audit::model::{Confidence, Severity};
use cargo_cancel_audit::rules::RuleRegistry;
use cargo_cancel_audit::workspace::discover_targets;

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
    let min_confidence = args
        .min_confidence
        .or(config.min_confidence)
        .unwrap_or(Confidence::Medium);
    let disabled_rules: HashSet<String> = config
        .disabled_rules
        .into_iter()
        .map(|s| s.to_ascii_uppercase())
        .collect();

    let targets = discover_targets(&args.path, &config.ignore_paths).map_err(|e| e.to_string())?;

    let mut all_findings = Vec::new();
    let mut parse_warnings = Vec::new();

    for target in &targets {
        let source = match std::fs::read_to_string(&target.path) {
            Ok(s) => s,
            Err(err) => {
                parse_warnings.push(format!("{}: read error: {err}", target.path.display()));
                continue;
            }
        };
        let options = AnalyzeOptions {
            has_tokio_dep: target.has_tokio_dep,
            include_tests: args.include_tests,
            min_confidence,
            disabled_rules: disabled_rules.clone(),
        };
        let report = analyze_source(&target.path, &source, &registry, &options);
        all_findings.extend(report.findings);
        parse_warnings.extend(report.parse_warnings);
    }

    all_findings.sort_by(|a, b| {
        a.span
            .file
            .cmp(&b.span.file)
            .then_with(|| a.span.line.cmp(&b.span.line))
            .then_with(|| a.span.col.cmp(&b.span.col))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    if !args.quiet {
        for warn in &parse_warnings {
            eprintln!("warning: {warn}");
        }
    }

    let mut stdout = io::stdout().lock();
    match args.format {
        OutputFormat::Json => {
            serde_json::to_writer_pretty(&mut stdout, &all_findings)
                .map_err(|e| e.to_string())?;
            writeln!(stdout).map_err(|e| e.to_string())?;
        }
        OutputFormat::Human | OutputFormat::Sarif => {
            for f in &all_findings {
                writeln!(
                    stdout,
                    "{}:{}:{}: {} [{}] ({}) {}",
                    f.span.file.display(),
                    f.span.line,
                    f.span.col,
                    f.severity,
                    f.rule_id,
                    f.context,
                    f.message
                )
                .map_err(|e| e.to_string())?;
            }
            writeln!(
                stdout,
                "Scanned {} file(s): {} finding(s)",
                targets.len(),
                all_findings.len()
            )
            .map_err(|e| e.to_string())?;
        }
    }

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
