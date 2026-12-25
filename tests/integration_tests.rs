use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cargo-cancel-audit"))
}

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(rel)
}

#[test]
fn test_true_positives_exit_code_1_and_expected_rules() {
    let output = bin()
        .args([
            fixture("true_positives.rs").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");

    assert_eq!(
        output.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    let ids: HashSet<&str> = doc["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .filter_map(|f| f["rule_id"].as_str())
        .collect();

    for expected in [
        "CA001", "CA002", "CA003", "CA004", "CA005", "CA006", "CA007", "CA008", "CA009", "CA010",
        "CA101", "CA201", "CA202", "CA203", "CA204",
    ] {
        assert!(ids.contains(expected), "missing rule {expected} in {ids:?}");
    }
}

#[test]
fn test_true_negatives_exit_code_0_and_zero_findings() {
    let output = bin()
        .args([
            fixture("true_negatives.rs").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");

    assert_eq!(output.status.code(), Some(0));
    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    assert_eq!(doc["findings"].as_array().unwrap().len(), 0);
    assert_eq!(doc["summary"]["errors"].as_u64(), Some(0));
    assert_eq!(doc["summary"]["warnings"].as_u64(), Some(0));
}

#[test]
fn test_suppressions_filter_targeted_rules() {
    let output = bin()
        .args([
            fixture("suppressions.rs").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");

    assert_eq!(output.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    let findings = doc["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2, "unexpected findings: {findings:#?}");
    assert!(findings.iter().all(|f| f["rule_id"] == "CA005"));
}

#[test]
fn test_json_output_is_valid_schema_v1() {
    let output = bin()
        .args([
            fixture("true_positives.rs").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");

    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["tool"]["name"], "cargo-cancel-audit");
    assert!(doc["summary"]["files_scanned"].as_u64().unwrap() >= 1);

    let first = &doc["findings"][0];
    for key in [
        "rule_id",
        "symbol",
        "category",
        "severity",
        "confidence",
        "context",
        "span",
        "snippet",
        "message",
        "suggested_fix",
        "doc_url",
    ] {
        assert!(
            first.get(key).is_some(),
            "missing key `{key}` in finding: {first}"
        );
    }
}

#[test]
fn test_sarif_output_is_valid_v2_1_0() {
    let output = bin()
        .args([
            fixture("true_positives.rs").to_str().unwrap(),
            "--format",
            "sarif",
        ])
        .output()
        .expect("run binary");

    assert_eq!(output.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid sarif json");
    assert_eq!(doc["version"], "2.1.0");
    assert_eq!(
        doc["$schema"],
        "https://json.schemastore.org/sarif-2.1.0.json"
    );

    let run = &doc["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "cargo-cancel-audit");
    assert!(
        !run["tool"]["driver"]["rules"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let results = run["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startLine"]
            .as_u64()
            .unwrap()
            >= 1
    );
}

#[test]
fn test_sample_workspace_isolates_non_tokio_crate() {
    let output = bin()
        .args([
            fixture("sample_workspace").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run binary");

    assert_eq!(output.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    let findings = doc["findings"].as_array().unwrap();
    assert_eq!(
        findings.len(),
        1,
        "expected only with_tokio finding: {findings:#?}"
    );
    assert!(
        findings[0]["span"]["file"]
            .as_str()
            .unwrap()
            .contains("with_tokio")
    );
    assert_eq!(findings[0]["rule_id"], "CA001");
}

#[test]
fn test_cargo_subcommand_invocation_form() {
    let output = bin()
        .args([
            "cancel-audit",
            fixture("true_negatives.rs").to_str().unwrap(),
            "--format",
            "human",
        ])
        .output()
        .expect("run binary as cargo subcommand");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Scanned 1 files: 0 error(s), 0 warning(s), 0 info(s)"));
}
