use crate::lexer::SwiftFile;
use globset::{Glob, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub fn compile_globs(patterns: &[String]) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            builder.add(g);
        }
        // Convenience: if pattern is a directory prefix without glob chars, match inside it too
        if !p.contains('*') && !p.contains('?') && !p.contains('[') {
            let trimmed = p.trim_end_matches('/');
            if let Ok(g) = Glob::new(&format!("{}/**", trimmed)) {
                builder.add(g);
            }
        }
    }
    builder.build().unwrap_or_else(|_| GlobSet::empty())
}

pub fn discover_swift_files(root: &Path, dirs: &[String], exclude: &GlobSet) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    for d in dirs {
        let base = if d == "." {
            root.to_path_buf()
        } else {
            root.join(d)
        };
        if !base.exists() {
            continue;
        }
        if base.is_file() {
            if base.extension().is_some_and(|e| e == "swift") {
                let rel = rel_string(&base, root);
                if !exclude.is_match(&rel) && seen.insert(rel) {
                    result.push(base);
                }
            }
            continue;
        }

        for entry in WalkDir::new(&base)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                let p = e.path();
                if p == base {
                    return true;
                }
                let rel = rel_string(p, root);
                if e.file_type().is_dir() {
                    if !exclude.is_empty() {
                        let rel_dir = format!("{}/", rel);
                        if exclude.is_match(&rel) || exclude.is_match(&rel_dir) {
                            return false;
                        }
                    }
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        if matches!(
                            name,
                            ".git" | ".build" | "DerivedData" | "target" | "node_modules"
                        ) {
                            return false;
                        }
                    }
                }
                true
            })
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if p.extension().is_none_or(|e| e != "swift") {
                continue;
            }
            let rel = rel_string(p, root);
            if exclude.is_match(&rel) {
                continue;
            }
            if seen.insert(rel) {
                result.push(p.to_path_buf());
            }
        }
    }

    result.sort();
    result
}

pub fn rel_string(path: &Path, root: &Path) -> String {
    let s = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    if s.contains('\\') {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

pub fn load_swift_files_parallel(
    root: &Path,
    paths: &[PathBuf],
    ignore_aliases: &[String],
    forbidden_ignores: &[String],
) -> BTreeMap<String, SwiftFile> {
    let loaded: Vec<(String, SwiftFile)> = paths
        .par_iter()
        .filter_map(|p| {
            let sf = SwiftFile::load(p, root, ignore_aliases, forbidden_ignores).ok()?;
            Some((sf.rel_path.clone(), sf))
        })
        .collect();
    loaded.into_iter().collect()
}

pub fn file_matches_dir_or_glob(rel_path: &str, patterns: &[String], globs: &GlobSet) -> bool {
    if globs.is_match(rel_path) {
        return true;
    }
    for p in patterns {
        let trimmed = p.trim_matches('/').trim_end_matches("/**");
        if trimmed == "." {
            return true;
        }
        if rel_path == trimmed
            || (rel_path.starts_with(trimmed)
                && rel_path.as_bytes().get(trimmed.len()) == Some(&b'/'))
        {
            return true;
        }
    }
    false
}
