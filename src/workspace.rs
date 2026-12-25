use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use cargo_metadata::MetadataCommand;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use syn::{Attribute, Item};

use crate::model::AuditError;

const SKIPPED_NON_PROD_DIRS: &[&str] = &["tests", "benches", "examples"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetFile {
    pub path: PathBuf,
    pub has_tokio_dep: bool,
}

pub fn discover_targets(
    target_path: &Path,
    ignore_globs: &[String],
    include_tests: bool,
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

    let mut targets = if let Some(manifest_path) = manifest
        && let Ok(found) =
            discover_via_cargo_metadata(&manifest_path, target_path, &globset, include_tests)
    {
        found
    } else {
        discover_via_walk(target_path, false, &globset, !include_tests)
    };

    if !include_tests {
        filter_external_cfg_test_modules(&mut targets);
    }

    Ok(targets)
}

/// Returns the canonical paths of `.rs` files added, copied, modified, or
/// renamed relative to `git_ref`, plus untracked `.rs` files.
pub fn collect_git_diff_files(path: &Path, git_ref: &str) -> Result<HashSet<PathBuf>, AuditError> {
    let dir = if path.is_file() {
        path.parent().unwrap_or_else(|| Path::new("."))
    } else {
        path
    };

    let root_out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| AuditError::Metadata(format!("failed to invoke git: {e}")))?;

    if !root_out.status.success() {
        let stderr = String::from_utf8_lossy(&root_out.stderr);
        return Err(AuditError::Metadata(format!(
            "not a git repository (or git failed): {}",
            stderr.trim()
        )));
    }

    let repo_root = PathBuf::from(String::from_utf8_lossy(&root_out.stdout).trim());
    let mut changed = HashSet::new();

    let diff_out = Command::new("git")
        .arg("-C")
        .arg(&repo_root)
        .args(["diff", "--name-only", "--diff-filter=ACMR", git_ref])
        .output()
        .map_err(|e| AuditError::Metadata(format!("failed to run git diff: {e}")))?;

    if !diff_out.status.success() {
        let stderr = String::from_utf8_lossy(&diff_out.stderr);
        return Err(AuditError::Metadata(format!(
            "git diff against '{git_ref}' failed: {}",
            stderr.trim()
        )));
    }

    for line in String::from_utf8_lossy(&diff_out.stdout).lines() {
        let rel = line.trim();
        if rel.is_empty() {
            continue;
        }
        let full = repo_root.join(rel);
        if full.extension().and_then(|e| e.to_str()) == Some("rs") && full.exists() {
            changed.insert(full.canonicalize().unwrap_or(full));
        }
    }

    let untracked_out = Command::new("git")
        .arg("-C")
        .arg(&repo_root)
        .args(["ls-files", "--others", "--exclude-standard"])
        .output()
        .map_err(|e| AuditError::Metadata(format!("failed to run git ls-files: {e}")))?;

    if untracked_out.status.success() {
        for line in String::from_utf8_lossy(&untracked_out.stdout).lines() {
            let rel = line.trim();
            if rel.is_empty() {
                continue;
            }
            let full = repo_root.join(rel);
            if full.extension().and_then(|e| e.to_str()) == Some("rs") && full.exists() {
                changed.insert(full.canonicalize().unwrap_or(full));
            }
        }
    }

    Ok(changed)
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
        let pkg_dir: PathBuf = pkg
            .manifest_path
            .parent()
            .map(Into::into)
            .unwrap_or_default();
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
    include_tests: bool,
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

        let explicit_subdir =
            canonical_scope != canonical_pkg && canonical_scope.starts_with(&canonical_pkg);
        let walk_root = if explicit_subdir { scope_dir } else { &pkg_dir };
        let skip_top_non_prod = !include_tests && !explicit_subdir;

        let has_tokio_dep = package_has_tokio(pkg);
        for file in discover_via_walk(walk_root, has_tokio_dep, globset, skip_top_non_prod) {
            let key = file
                .path
                .canonicalize()
                .unwrap_or_else(|_| file.path.clone());
            if seen.insert(key) {
                targets.push(file);
            }
        }
    }

    targets.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(targets)
}

fn package_has_tokio(pkg: &cargo_metadata::Package) -> bool {
    pkg.dependencies
        .iter()
        .any(|dep| dep.name == "tokio" || dep.rename.as_deref() == Some("tokio"))
}

fn discover_via_walk(
    root: &Path,
    has_tokio_dep: bool,
    globset: &GlobSet,
    skip_top_non_prod: bool,
) -> Vec<TargetFile> {
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut files = Vec::new();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .git_ignore(true)
        .filter_entry(move |entry| {
            if !entry.file_type().is_some_and(|ft| ft.is_dir()) {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            if name == "target" || name == ".git" {
                return false;
            }
            if skip_top_non_prod && SKIPPED_NON_PROD_DIRS.contains(&name.as_ref()) {
                let parent = entry.path().parent().unwrap_or(entry.path());
                let canonical_parent = parent
                    .canonicalize()
                    .unwrap_or_else(|_| parent.to_path_buf());
                if canonical_parent == canonical_root {
                    return false;
                }
            }
            true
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

fn filter_external_cfg_test_modules(targets: &mut Vec<TargetFile>) {
    let mut excluded_files: HashSet<PathBuf> = HashSet::new();
    let mut excluded_dirs: HashSet<PathBuf> = HashSet::new();

    for target in targets.iter() {
        let Ok(source) = std::fs::read_to_string(&target.path) else {
            continue;
        };
        if !source.contains("cfg(test)") {
            continue;
        }
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };

        let Some(base_dir) = module_base_dir(&target.path) else {
            continue;
        };

        for item in &file.items {
            collect_cfg_test_mods(item, &base_dir, &mut excluded_files, &mut excluded_dirs);
        }
    }

    if excluded_files.is_empty() && excluded_dirs.is_empty() {
        return;
    }

    // Iterate to also remove files excluded by transitively excluded test modules.
    targets.retain(|target| {
        let canon = target
            .path
            .canonicalize()
            .unwrap_or_else(|_| target.path.clone());
        if excluded_files.contains(&canon) {
            return false;
        }
        !excluded_dirs.iter().any(|dir| canon.starts_with(dir))
    });
}

fn module_base_dir(path: &Path) -> Option<PathBuf> {
    let file_name = path.file_name()?.to_str()?;
    let parent = path.parent()?;
    if matches!(file_name, "lib.rs" | "main.rs" | "mod.rs") {
        Some(parent.to_path_buf())
    } else {
        let stem = path.file_stem()?;
        Some(parent.join(stem))
    }
}

fn collect_cfg_test_mods(
    item: &Item,
    base_dir: &Path,
    excluded_files: &mut HashSet<PathBuf>,
    excluded_dirs: &mut HashSet<PathBuf>,
) {
    let Item::Mod(item_mod) = item else {
        return;
    };
    if item_mod.content.is_some() {
        // Inline `#[cfg(test)] mod tests { ... }` is skipped by the AST visitor.
        // Still check if it contains nested external `mod foo;` declarations.
        if let Some((_, items)) = &item_mod.content {
            let sub_base = base_dir.join(item_mod.ident.to_string());
            for child in items {
                collect_cfg_test_mods(child, &sub_base, excluded_files, excluded_dirs);
            }
        }
        return;
    }
    if !has_cfg_test(&item_mod.attrs) {
        return;
    }

    if let Some(explicit) = extract_path_attr(&item_mod.attrs) {
        let candidate = base_dir.join(explicit);
        let canon = candidate.canonicalize().unwrap_or(candidate);
        excluded_files.insert(canon);
        return;
    }

    let name = item_mod.ident.to_string();
    let file_candidate = base_dir.join(format!("{name}.rs"));
    let dir_candidate = base_dir.join(&name);
    if file_candidate.exists() {
        let canon = file_candidate.canonicalize().unwrap_or(file_candidate);
        excluded_files.insert(canon);
    }
    if dir_candidate.is_dir() {
        let canon = dir_candidate.canonicalize().unwrap_or(dir_candidate);
        excluded_dirs.insert(canon);
    }
}

fn has_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn extract_path_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.path().is_ident("path")
            && let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(el) = &nv.value
            && let syn::Lit::Str(s) = &el.lit
        {
            return Some(s.value());
        }
    }
    None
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

        let targets = discover_targets(&ws, &[], false).expect("should discover sample workspace");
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

        let targets = discover_targets(&file, &[], false).expect("single file should succeed");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].path, file);
        assert!(!targets[0].has_tokio_dep);
    }

    #[test]
    fn test_excludes_tests_dir_and_external_cfg_test_mod_by_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join("tests")).unwrap();
        std::fs::create_dir_all(dir.path().join("examples")).unwrap();
        std::fs::write(
            dir.path().join("src/lib.rs"),
            "#[cfg(test)]\nmod helper_test;\npub fn ok() {}\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("src/helper_test.rs"), "pub fn t() {}\n").unwrap();
        std::fs::write(dir.path().join("tests/it.rs"), "fn it() {}\n").unwrap();
        std::fs::write(dir.path().join("examples/ex.rs"), "fn main() {}\n").unwrap();

        let default_targets = discover_targets(dir.path(), &[], false).unwrap();
        let default_names: Vec<_> = default_targets
            .iter()
            .map(|t| {
                t.path
                    .strip_prefix(dir.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(default_names, vec!["src/lib.rs"]);

        let all_targets = discover_targets(dir.path(), &[], true).unwrap();
        assert_eq!(all_targets.len(), 4);
    }
}
