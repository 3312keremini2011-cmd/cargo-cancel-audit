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

#[test]
fn test_nonexistent_path_returns_exit_2() {
    let output = bin()
        .args(["/tmp/definitely-does-not-exist-cancel-audit-xyz"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn test_invalid_config_returns_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cancel-audit.toml");
    std::fs::write(&cfg, "fail_on = [[[invalid").unwrap();
    let output = bin()
        .args([
            dir.path().to_str().unwrap(),
            "--config",
            cfg.to_str().unwrap(),
        ])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn test_unknown_explain_rule_returns_exit_2() {
    let output = bin()
        .args(["--explain", "CA999"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn test_fail_on_warning_vs_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fairness.rs");
    std::fs::write(
        &file,
        r#"
use tokio::sync::Notify;
pub async fn run(n: &Notify) {
    loop {
        tokio::select! {
            _ = n.notified() => {}
        }
    }
}
"#,
    )
    .unwrap();

    let default_out = bin()
        .args([file.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("run binary");
    assert_eq!(default_out.status.code(), Some(0));

    let warn_out = bin()
        .args([file.to_str().unwrap(), "--fail-on", "warning"])
        .output()
        .expect("run binary");
    assert_eq!(warn_out.status.code(), Some(1));
}

#[test]
fn test_min_severity_info_and_pedantic() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("oneshot.rs");
    std::fs::write(
        &file,
        r#"
use tokio::sync::Notify;
pub async fn once(n: &Notify) {
    tokio::select! {
        _ = n.notified() => {}
    }
}
"#,
    )
    .unwrap();

    let def = bin()
        .args([file.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(def.status.code(), Some(0));
    let def_doc: Value = serde_json::from_slice(&def.stdout).unwrap();
    assert_eq!(def_doc["findings"].as_array().unwrap().len(), 0);

    let info = bin()
        .args([
            file.to_str().unwrap(),
            "--min-severity",
            "info",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(info.status.code(), Some(0));
    let info_doc: Value = serde_json::from_slice(&info.stdout).unwrap();
    assert_eq!(info_doc["findings"].as_array().unwrap().len(), 1);
    assert_eq!(info_doc["findings"][0]["severity"], "info");

    let pedantic = bin()
        .args([file.to_str().unwrap(), "--pedantic", "--format", "json"])
        .output()
        .unwrap();
    let ped_doc: Value = serde_json::from_slice(&pedantic.stdout).unwrap();
    assert_eq!(ped_doc["findings"].as_array().unwrap().len(), 1);
}

#[test]
fn test_include_tests_vs_default_skipping() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ntokio = \"1\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::create_dir_all(dir.path().join("tests")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "#[cfg(test)]\nmod extra_test;\npub fn clean() {}\n",
    )
    .unwrap();
    let unsafe_code = r#"
use tokio::io::AsyncReadExt;
pub async fn bad<R: AsyncReadExt + Unpin>(r: &mut R) {
    let mut b = [0u8; 8];
    tokio::select! {
        _ = r.read_exact(&mut b) => {}
    }
}
"#;
    std::fs::write(dir.path().join("src/extra_test.rs"), unsafe_code).unwrap();
    std::fs::write(dir.path().join("tests/it.rs"), unsafe_code).unwrap();

    let def = bin()
        .args([dir.path().to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(def.status.code(), Some(0));
    let def_doc: Value = serde_json::from_slice(&def.stdout).unwrap();
    assert_eq!(def_doc["summary"]["files_scanned"], 1);
    assert_eq!(def_doc["findings"].as_array().unwrap().len(), 0);

    let inc = bin()
        .args([
            dir.path().to_str().unwrap(),
            "--include-tests",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(inc.status.code(), Some(1));
    let inc_doc: Value = serde_json::from_slice(&inc.stdout).unwrap();
    assert_eq!(inc_doc["summary"]["files_scanned"], 3);
    assert_eq!(inc_doc["findings"].as_array().unwrap().len(), 2);
}

#[test]
fn test_max_depth_zero_disables_call_graph() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("indirect.rs");
    std::fs::write(
        &file,
        r#"
use tokio::io::AsyncReadExt;
async fn helper_read<R: AsyncReadExt + Unpin>(r: &mut R, b: &mut [u8]) {
    r.read_exact(b).await.ok();
}
pub async fn outer<R: AsyncReadExt + Unpin>(r: &mut R) {
    let mut b = [0u8; 8];
    tokio::select! {
        _ = helper_read(r, &mut b) => {}
    }
}
"#,
    )
    .unwrap();

    let with_cg = bin()
        .args([file.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(with_cg.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&with_cg.stdout).unwrap();
    assert_eq!(doc["findings"].as_array().unwrap().len(), 1);
    assert!(
        !doc["findings"][0]["call_chain"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let no_cg = bin()
        .args([
            file.to_str().unwrap(),
            "--max-depth",
            "0",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(no_cg.status.code(), Some(0));
    let no_doc: Value = serde_json::from_slice(&no_cg.stdout).unwrap();
    assert_eq!(no_doc["findings"].as_array().unwrap().len(), 0);
}

#[test]
fn test_custom_extra_rules_via_config() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cancel-audit.toml");
    std::fs::write(
        &cfg,
        r#"
[[extra_rules]]
id = "APP001"
symbol = "CustomClient::recv_packet"
match_names = ["recv_packet"]
call_kind = "method"
arity = [1]
category = "data-loss"
severity = "error"
message = "Custom recv_packet is not cancel safe."
suggested_fix = "Pin outside loop."
"#,
    )
    .unwrap();
    let file = dir.path().join("app.rs");
    std::fs::write(
        &file,
        r#"
use tokio::select;
pub async fn handler(client: &mut Client, buf: &mut [u8]) {
    select! {
        _ = client.recv_packet(buf) => {}
    }
}
"#,
    )
    .unwrap();

    let out = bin()
        .args([
            file.to_str().unwrap(),
            "--config",
            cfg.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["findings"][0]["rule_id"], "APP001");
}

#[test]
fn test_empty_dir_and_unicode_and_partial_syntax_error() {
    let empty = tempfile::tempdir().unwrap();
    let empty_out = bin()
        .args([empty.path().to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(empty_out.status.code(), Some(0));
    let empty_doc: Value = serde_json::from_slice(&empty_out.stdout).unwrap();
    assert_eq!(empty_doc["summary"]["files_scanned"], 0);

    let mixed = tempfile::tempdir().unwrap();
    std::fs::write(mixed.path().join("broken.rs"), "pub fn oops( {{{").unwrap();
    std::fs::write(
        mixed.path().join("unicode_valid.rs"),
        r#"
// Türkçe yorum: çğıöşü ÇĞIÖŞÜ — 🚀
use tokio::io::AsyncReadExt;
pub async fn oku<R: AsyncReadExt + Unpin>(r: &mut R) {
    let mut tampon = [0u8; 16]; // veri tamponu: şğüöç
    tokio::select! {
        _ = r.read_exact(&mut tampon) => {}
    }
}
"#,
    )
    .unwrap();

    let out = bin()
        .args([mixed.path().to_str().unwrap(), "--format", "human"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stderr.contains("parse error"),
        "expected parse error warning on stderr: {stderr}"
    );
    assert!(
        stdout.contains("CA001"),
        "expected CA001 finding in human output: {stdout}"
    );
    assert!(stdout.contains("Scanned 2 files: 1 error(s)"));
}

#[test]
fn test_file_level_ignore_directive() {
    let dir = tempfile::tempdir().unwrap();
    let ignore_all = dir.path().join("all_ignored.rs");
    std::fs::write(
        &ignore_all,
        r#"// cancel-audit: ignore-file -- legacy module
use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub async fn legacy<R: AsyncReadExt + Unpin, W: AsyncWriteExt + Unpin>(r: &mut R, w: &mut W) {
    let mut b = [0u8; 8];
    tokio::select! {
        _ = r.read_exact(&mut b) => {}
        _ = w.write_all(&b) => {}
    }
}
"#,
    )
    .unwrap();

    let ignore_one = dir.path().join("one_ignored.rs");
    std::fs::write(
        &ignore_one,
        r#"// cancel-audit: ignore-file[CA001] -- read_exact ok here
use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub async fn partial<R: AsyncReadExt + Unpin, W: AsyncWriteExt + Unpin>(r: &mut R, w: &mut W) {
    let mut b = [0u8; 8];
    tokio::select! {
        _ = r.read_exact(&mut b) => {}
        _ = w.write_all(&b) => {}
    }
}
"#,
    )
    .unwrap();

    let out = bin()
        .args([dir.path().to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = doc["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "expected only CA005: {findings:#?}");
    assert_eq!(findings[0]["rule_id"], "CA005");
}

#[test]
fn test_git_diff_only_reports_changed_files() {
    let dir = tempfile::tempdir().unwrap();
    let run_git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .status()
            .expect("git command");
        assert!(status.success(), "git {args:?} failed");
    };

    run_git(&["init"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(
        dir.path().join("old_bad.rs"),
        r#"use tokio::io::AsyncReadExt;
pub async fn old<R: AsyncReadExt + Unpin>(r: &mut R) {
    let mut b = [0u8; 8];
    tokio::select! {
        _ = r.read_exact(&mut b) => {}
    }
}
"#,
    )
    .unwrap();
    run_git(&["add", "old_bad.rs"]);
    run_git(&["commit", "-m", "initial"]);

    std::fs::write(
        dir.path().join("new_bad.rs"),
        r#"use tokio::io::AsyncWriteExt;
pub async fn fresh<W: AsyncWriteExt + Unpin>(w: &mut W) {
    let b = [0u8; 8];
    tokio::select! {
        _ = w.write_all(&b) => {}
    }
}
"#,
    )
    .unwrap();
    run_git(&["add", "new_bad.rs"]);
    run_git(&["commit", "-m", "add new_bad"]);

    let out = bin()
        .args([
            dir.path().to_str().unwrap(),
            "--git-diff",
            "HEAD~1",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["summary"]["files_scanned"], 1);
    let findings = doc["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "expected only new_bad.rs: {findings:#?}");
    assert_eq!(findings[0]["rule_id"], "CA005");
    assert!(
        findings[0]["span"]["file"]
            .as_str()
            .unwrap()
            .contains("new_bad.rs")
    );
}
