use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
enum LineSuppression {
    #[default]
    None,
    All,
    Rules(HashSet<String>),
}

#[derive(Debug, Clone, Default)]
pub struct SuppressionMap {
    by_line: HashMap<usize, LineSuppression>,
}

const DIRECTIVE_PREFIX: &str = "cancel-audit:";

impl SuppressionMap {
    pub fn from_source(source: &str) -> Self {
        let mut by_line = HashMap::new();

        for (idx, line) in source.lines().enumerate() {
            let line_no = idx + 1;
            if let Some(suppression) = parse_line_directive(line) {
                by_line.insert(line_no, suppression);
            }
        }

        Self { by_line }
    }

    /// Returns `true` if a finding for `rule_id` at 1-based `line` is suppressed
    /// by a directive on `line` itself or on the immediately preceding line.
    pub fn is_suppressed(&self, line: usize, rule_id: &str) -> bool {
        if self.matches_line(line, rule_id) {
            return true;
        }
        line > 1 && self.matches_line(line - 1, rule_id)
    }

    fn matches_line(&self, line: usize, rule_id: &str) -> bool {
        match self.by_line.get(&line) {
            Some(LineSuppression::All) => true,
            Some(LineSuppression::Rules(ids)) => ids.contains(&rule_id.to_ascii_uppercase()),
            Some(LineSuppression::None) | None => false,
        }
    }
}

fn parse_line_directive(line: &str) -> Option<LineSuppression> {
    let comment_start = line.find("//")?;
    let comment = line[comment_start + 2..].trim();
    let rest = comment.strip_prefix(DIRECTIVE_PREFIX)?.trim();
    let rest = rest.strip_prefix("ignore")?.trim();

    if let Some(after_bracket) = rest.strip_prefix('[') {
        let close = after_bracket.find(']')?;
        let inner = &after_bracket[..close];
        let mut ids = HashSet::new();
        for part in inner.split(',') {
            let id = part.trim();
            if !id.is_empty() {
                ids.insert(id.to_ascii_uppercase());
            }
        }
        if ids.is_empty() {
            None
        } else {
            Some(LineSuppression::Rules(ids))
        }
    } else if rest.is_empty() || rest.starts_with("--") || rest.starts_with('-') {
        Some(LineSuppression::All)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inline_ignore_all() {
        let src = "let x = 1;\n_ = r.read_exact(&mut buf) => {} // cancel-audit: ignore\n";
        let map = SuppressionMap::from_source(src);
        assert!(map.is_suppressed(2, "CA001"));
        assert!(map.is_suppressed(2, "CA005"));
        assert!(!map.is_suppressed(1, "CA001"));
        // Also applies to the immediately following line.
        assert!(map.is_suppressed(3, "CA001"));
    }

    #[test]
    fn test_previous_line_ignore_specific_rule() {
        let src = "// cancel-audit: ignore[CA001, ca005]\n_ = r.read_exact(&mut buf) => {}\n";
        let map = SuppressionMap::from_source(src);
        assert!(map.is_suppressed(2, "CA001"));
        assert!(map.is_suppressed(2, "CA005"));
        assert!(map.is_suppressed(2, "ca001"));
        assert!(!map.is_suppressed(2, "CA007"));
    }

    #[test]
    fn test_different_rule_id_not_suppressed() {
        let src = "// cancel-audit: ignore[CA201]\n_ = w.write_all(&buf) => {}\n";
        let map = SuppressionMap::from_source(src);
        assert!(!map.is_suppressed(2, "CA005"));
        assert!(map.is_suppressed(2, "CA201"));
    }

    #[test]
    fn test_ignore_with_reason_comment() {
        let src = concat!(
            "// cancel-audit: ignore -- stream is dropped on cancel\n",
            "_ = r.read_exact(&mut buf) => {}\n",
            "// cancel-audit: ignore[CA005] -- intentional\n",
            "_ = w.write_all(&buf) => {}\n",
        );
        let map = SuppressionMap::from_source(src);
        assert!(map.is_suppressed(2, "CA001"));
        assert!(map.is_suppressed(4, "CA005"));
        assert!(!map.is_suppressed(4, "CA001"));
    }
}
