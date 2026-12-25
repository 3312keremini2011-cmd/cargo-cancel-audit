use std::path::Path;

use serde::Deserialize;

use crate::model::{AuditError, Confidence, CustomRule, Severity};

pub const DEFAULT_CONFIG_FILE: &str = "cancel-audit.toml";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    pub fail_on: Option<Severity>,
    pub min_confidence: Option<Confidence>,
    pub min_severity: Option<Severity>,
    pub max_depth: Option<usize>,
    #[serde(default)]
    pub ignore_paths: Vec<String>,
    #[serde(default)]
    pub disabled_rules: Vec<String>,
    #[serde(default)]
    pub extra_rules: Vec<CustomRule>,
}

impl Config {
    pub fn load(explicit_path: Option<&Path>, root: &Path) -> Result<Self, AuditError> {
        let path = match explicit_path {
            Some(p) => p.to_path_buf(),
            None => {
                let search_root = if root.is_file() {
                    root.parent().unwrap_or_else(|| Path::new("."))
                } else {
                    root
                };
                let candidate = search_root.join(DEFAULT_CONFIG_FILE);
                if !candidate.exists() {
                    return Ok(Self::default());
                }
                candidate
            }
        };

        let raw = std::fs::read_to_string(&path).map_err(|source| AuditError::Io {
            path: path.clone(),
            source,
        })?;
        Self::from_toml_str(&raw, &path)
    }

    pub fn from_toml_str(raw: &str, path: &Path) -> Result<Self, AuditError> {
        toml::from_str(raw).map_err(|err| AuditError::Config {
            path: path.to_path_buf(),
            message: err.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CallKind, RuleCategory};

    #[test]
    fn test_config_toml_parses_extra_rules_and_ignores() {
        let toml_str = r#"
            fail_on = "warning"
            min_confidence = "high"
            ignore_paths = ["**/generated/**", "benches/**"]
            disabled_rules = ["CA201"]

            [[extra_rules]]
            id = "CUSTOM001"
            symbol = "MyClient::read_frame"
            match_names = ["read_frame"]
            call_kind = "method"
            arity = [1]
            category = "data-loss"
            severity = "error"
            message = "Custom read_frame is not cancel safe."
            suggested_fix = "Pin outside loop."
            doc_url = "https://example.com/docs"
        "#;

        let cfg = Config::from_toml_str(toml_str, Path::new("cancel-audit.toml")).unwrap();
        assert_eq!(cfg.fail_on, Some(Severity::Warning));
        assert_eq!(cfg.min_confidence, Some(Confidence::High));
        assert_eq!(cfg.ignore_paths.len(), 2);
        assert_eq!(cfg.disabled_rules, vec!["CA201"]);
        assert_eq!(cfg.extra_rules.len(), 1);
        assert_eq!(cfg.extra_rules[0].id, "CUSTOM001");
        assert_eq!(cfg.extra_rules[0].call_kind, CallKind::Method);
        assert_eq!(cfg.extra_rules[0].category, RuleCategory::DataLoss);
    }

    #[test]
    fn test_missing_default_config_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load(None, dir.path()).unwrap();
        assert!(cfg.fail_on.is_none());
        assert!(cfg.ignore_paths.is_empty());
        assert!(cfg.extra_rules.is_empty());
    }
}
