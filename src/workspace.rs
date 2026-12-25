use std::collections::HashSet;
use std::path::{Path, PathBuf};

use cargo_metadata::MetadataCommand;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;

use crate::model::AuditError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetFile {
    pub path: PathBuf,
    pub has_tokio_dep: bool,
}

pub fn discover_targets(
    target_path: &Path,
    ignore_globs: &[String],
) -> Result<Vec<TargetFile>, AuditError> {
    if !target_path.exists() {
        return Err(AuditError::Io {
            path: target_path.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "path does not exist"),
        });
    }

    let globset = build_globset(ignore_globs, target_path)?;

    if target_path.is_file() {
        if target_path.extension().and_then(|e| e.to_str()) != Some("rs") {
            return Ok(Vec::new());
        }
        let has_tokio_dep = target_path
            .parent()
            .and_then(find_ancestor_manifest)
            .and_then(|manifest| metadata_has_tokio_for_file(&manifest, target_path).ok())
            .unwrap_or(false);
        return Ok(vec![TargetFile {
            path: target_path.to_path_buf(),
            has_tokio_dep,
        }]);
    }

    let manifest = target_path
        .join("Cargo.toml")
        .exists()
        .then(|| target_path.join("Cargo.toml"))
        .or_else(|| find_ancestor_manifest(target_path));

    if let Some(manifest_path) = manifest
        && let Ok(targets) = discover_via_cargo_metadata(&manifest_path, target_path, &globset)
    {
        return Ok(targets);
    }

    Ok(discover_via_walk(target_path, false, &globset))
}

fn build_globset(ignore_globs: &[String], root: &Path) -> Result<GlobSet, AuditError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in ignore_globs {
        let glob = Glob::new(pattern).map_err(|err| AuditError::Config {
            path: root.to_path_buf(),
            message: format!("invalid ignore glob '{pattern}': {err}"),
        })?;
        builder.add(glob);
    }
    builder.build().map_err(|err| AuditError::Config {
        path: root.to_path_buf(),
        message: format!("failed to compile ignore globs: {err}"),
    })
}

fn find_ancestor_manifest(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(dir) = current {
        let candidate = dir.join("Cargo.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        current = dir.parent();
    }
    None
}

fn metadata_has_tokio_for_file(manifest: &Path, file: &Path) -> Result<bool, AuditError> {
    let metadata = MetadataCommand::new()
        .manifest_path(manifest)
        .no_deps()
        .exec()
        .map_err(|e| AuditError::Metadata(e.to_string()))?;

    let canonical_file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    for pkg in metadata.workspace_packages() {
        let pkg_dir: PathBuf = pkg.manifest_path.parent().map(Into::into).unwrap_or_default();
        let canonical_pkg = pkg_dir.canonicalize().unwrap_or(pkg_dir);
        if canonical_file.starts_with(&canonical_pkg) {
            return Ok(package_has_tokio(pkg));
        }
    }
    Ok(false)
}

fn discover_via_cargo_metadata(
    manifest: &Path,
    scope_dir: &Path,
    globset: &GlobSet,
) -> Result<Vec<TargetFile>, AuditError> {
    let metadata = MetadataCommand::new()
        .manifest_path(manifest)
        .no_deps()
        .exec()
        .map_err(|e| AuditError::Metadata(e.to_string()))?;

    let canonical_scope = scope_dir
        .canonicalize()
        .unwrap_or_else(|_| scope_dir.to_path_buf());

    let mut seen = HashSet::new();
    let mut targets = Vec::new();

    for pkg in metadata.workspace_packages() {
        let Some(pkg_dir_utf8) = pkg.manifest_path.parent() else {
            continue;
        };
        let pkg_dir: PathBuf = pkg_dir_utf8.into();
        let canonical_pkg = pkg_dir.canonicalize().unwrap_or_else(|_| pkg_dir.clone());

        // Restrict to packages that overlap the requested directory.
        if !canonical_pkg.starts_with(&canonical_scope)
            && !canonical_scope.starts_with(&canonical_pkg)
        {
            continue;
        }

        let walk_root = if canonical_scope.starts_with(&canonical_pkg) {
            scope_dir
        } else {
            &pkg_dir
        };

        let has_tokio_dep = package_has_tokio(pkg);
        for file in discover_via_walk(walk_root, has_tokio_dep, globset) {
            let key = file.path.canonicalize().unwrap_or_else(|_| file.path.clone());
            if seen.insert(key) {
                targets.push(file);
            }
        }
    }

    targets.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(targets)
}

fn package_has_tokio(pkg: &cargo_metadata::Package) -> bool {
    pkg.dependencies.iter().any(|dep| {
        dep.name == "tokio" || dep.rename.as_deref() == Some("tokio")
    })
}

fn discover_via_walk(root: &Path, has_tokio_dep: bool, globset: &GlobSet) -> Vec<TargetFile> {
    let mut files = Vec::new();
    let mut builder = WalkBuilder::new(root);
    builder.hidden(false).git_ignore(true).filter_entry(|entry| {
        let name = entry.file_name().to_string_lossy();
        !(entry.file_type().is_some_and(|ft| ft.is_dir())
            && (name == "target" || name == ".git"))
    });

    for entry in builder.build().flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(path);
        if globset.is_match(path) || globset.is_match(rel) {
            continue;
        }
        files.push(TargetFile {
            path: path.to_path_buf(),
            has_tokio_dep,
        });
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_workspace_discovery_marks_tokio_dependency_per_crate() {
        let ws = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("sample_workspace");

        let targets = discover_targets(&ws, &[]).expect("should discover sample workspace");
        assert!(
            targets.len() >= 2,
            "expected at least 2 rs files, got: {targets:?}"
        );

        let with_tokio = targets
            .iter()
            .find(|t| t.path.to_string_lossy().contains("with_tokio"))
            .expect("should include with_tokio crate");
        let without_tokio = targets
            .iter()
            .find(|t| t.path.to_string_lossy().contains("without_tokio"))
            .expect("should include without_tokio crate");

        assert!(with_tokio.has_tokio_dep);
        assert!(!without_tokio.has_tokio_dep);
    }

    #[test]
    fn test_single_file_fallback_works_without_cargo_toml() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("standalone.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();

        let targets = discover_targets(&file, &[]).expect("single file should succeed");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].path, file);
        assert!(!targets[0].has_tokio_dep);
    }
}
