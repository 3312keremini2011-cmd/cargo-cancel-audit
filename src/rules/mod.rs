pub mod catalog;

use crate::model::{CallKind, CustomRule, RuleEntry};

#[derive(Debug, Clone)]
pub struct RuleRegistry {
    rules: Vec<RuleEntry>,
}

impl RuleRegistry {
    pub fn default_builtin() -> Self {
        Self {
            rules: catalog::builtin_rules(),
        }
    }

    pub fn with_extra_rules(extra: Vec<CustomRule>) -> Self {
        let mut rules = catalog::builtin_rules();
        for custom in extra {
            rules.push(custom.into_rule_entry());
        }
        Self { rules }
    }

    pub fn match_method(&self, name: &str, arity: usize) -> Option<&RuleEntry> {
        self.rules
            .iter()
            .find(|rule| rule.matches(CallKind::Method, name, arity))
    }

    pub fn match_free_fn(&self, path_segments: &[String], arity: usize) -> Option<&RuleEntry> {
        let fn_name = path_segments.last()?.as_str();
        self.rules
            .iter()
            .find(|rule| rule.matches(CallKind::FreeFn, fn_name, arity))
    }

    pub fn get(&self, id: &str) -> Option<&RuleEntry> {
        self.rules
            .iter()
            .find(|rule| rule.id.eq_ignore_ascii_case(id))
    }

    pub fn all(&self) -> &[RuleEntry] {
        &self.rules
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn test_builtin_rules_have_unique_ids_and_valid_urls() {
        let registry = RuleRegistry::default_builtin();
        let mut ids = HashSet::new();
        for rule in registry.all() {
            assert!(
                ids.insert(rule.id.as_str()),
                "duplicate rule id: {}",
                rule.id
            );
            assert!(
                !rule.signatures.is_empty(),
                "rule {} has no signatures",
                rule.id
            );
            assert!(
                !rule.message.is_empty(),
                "rule {} has empty message",
                rule.id
            );
            assert!(
                !rule.suggested_fix.is_empty(),
                "rule {} has empty suggested_fix",
                rule.id
            );
            assert!(
                rule.doc_url.starts_with("https://docs.rs/tokio/"),
                "rule {} has unexpected doc_url: {}",
                rule.id,
                rule.doc_url
            );
        }
    }

    #[test]
    fn test_cancel_safe_methods_never_match() {
        let registry = RuleRegistry::default_builtin();
        let safe_methods = [
            ("read", 1),
            ("read_buf", 1),
            ("read_u8", 0),
            ("read_i8", 0),
            ("read_until", 2),
            ("write", 1),
            ("write_buf", 1),
            ("write_u8", 1),
            ("write_i8", 1),
            ("fill_buf", 0),
            ("next_line", 0),
            ("recv", 0),
            ("recv_many", 2),
            ("changed", 0),
            ("reserve", 0),
            ("accept", 0),
            ("tick", 0),
            ("closed", 0),
            ("flush", 0),
        ];

        for (name, arity) in safe_methods {
            assert!(
                registry.match_method(name, arity).is_none(),
                "cancel-safe method {name} (arity {arity}) falsely matched rule {:?}",
                registry.match_method(name, arity).map(|r| &r.id)
            );
        }
    }

    #[test]
    fn test_arity_prevents_false_matches() {
        let registry = RuleRegistry::default_builtin();

        assert_eq!(
            registry
                .match_method("read_exact", 1)
                .map(|r| r.id.as_str()),
            Some("CA001")
        );
        assert!(registry.match_method("read_exact", 0).is_none());
        assert!(registry.match_method("read_exact", 2).is_none());

        assert_eq!(
            registry.match_method("lock", 0).map(|r| r.id.as_str()),
            Some("CA201")
        );
        assert!(registry.match_method("lock", 1).is_none());

        // AsyncReadExt::read(&mut buf) [arity 1] vs RwLock::read() [arity 0]
        assert_eq!(
            registry.match_method("read", 0).map(|r| r.id.as_str()),
            Some("CA202")
        );
        assert!(registry.match_method("read", 1).is_none());

        // AsyncWriteExt::write(&buf) [arity 1] vs RwLock::write() [arity 0]
        assert_eq!(
            registry.match_method("write", 0).map(|r| r.id.as_str()),
            Some("CA202")
        );
        assert!(registry.match_method("write", 1).is_none());

        // reqwest::RequestBuilder::send() [arity 0] vs mpsc::Sender::send(msg) [arity 1] / send_timeout [arity 2]
        assert!(registry.match_method("send", 0).is_none());
        assert_eq!(
            registry.match_method("send", 1).map(|r| r.id.as_str()),
            Some("CA009")
        );
        assert_eq!(
            registry
                .match_method("send_timeout", 2)
                .map(|r| r.id.as_str()),
            Some("CA009")
        );
        assert_eq!(
            registry.match_method("wait", 0).map(|r| r.id.as_str()),
            Some("CA010")
        );

        // Semaphore::acquire() [arity 0] vs acquire_many(n) [arity 1]
        assert_eq!(
            registry.match_method("acquire", 0).map(|r| r.id.as_str()),
            Some("CA204")
        );
        assert!(registry.match_method("acquire", 1).is_none());
        assert_eq!(
            registry
                .match_method("acquire_many", 1)
                .map(|r| r.id.as_str()),
            Some("CA204")
        );
        assert!(registry.match_method("acquire_many", 0).is_none());
    }

    #[test]
    fn test_free_fn_matches_tokio_io_copy_variants() {
        let registry = RuleRegistry::default_builtin();

        let paths = [
            vec!["tokio".to_string(), "io".to_string(), "copy".to_string()],
            vec!["io".to_string(), "copy_buf".to_string()],
            vec!["copy_bidirectional".to_string()],
        ];
        for path in &paths {
            assert_eq!(
                registry.match_free_fn(path, 2).map(|r| r.id.as_str()),
                Some("CA008")
            );
            assert!(registry.match_free_fn(path, 1).is_none());
        }
        let with_sizes = vec![
            "tokio".to_string(),
            "io".to_string(),
            "copy_bidirectional_with_sizes".to_string(),
        ];
        assert_eq!(
            registry
                .match_free_fn(&with_sizes, 4)
                .map(|r| r.id.as_str()),
            Some("CA008")
        );
    }
}
