use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git_repo_toplevel(root: &Path) -> Result<PathBuf, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| format!("failed to invoke git: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git rev-parse failed: {}", stderr.trim()));
    }
    let toplevel = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(PathBuf::from(toplevel))
}

fn to_root_rel_swift(
    candidate_abs: &Path,
    canonical_root: &Path,
    raw_root: &Path,
) -> Option<String> {
    let is_swift = candidate_abs.extension().is_some_and(|e| e == "swift");
    if !is_swift || !candidate_abs.is_file() {
        return None;
    }
    let rel = candidate_abs
        .strip_prefix(canonical_root)
        .or_else(|_| candidate_abs.strip_prefix(raw_root))
        .ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Returns existing `.swift` files changed in git, relative to `root`.
///
/// - When `since_ref` is `None`, runs `git status --porcelain -uall -z` to
///   include staged, unstaged, renamed, and untracked `.swift` files.
/// - When `since_ref` is `Some(r)`, runs `git diff --name-only --diff-filter=ACMR -z <r>`.
pub fn git_changed_swift_files(
    root: &Path,
    since_ref: Option<&str>,
) -> Result<Vec<String>, String> {
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let toplevel = git_repo_toplevel(root)?;
    let canonical_top = toplevel.canonicalize().unwrap_or(toplevel);

    let mut found = BTreeSet::new();

    match since_ref {
        None => {
            let output = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["status", "--porcelain", "-uall", "-z"])
                .output()
                .map_err(|e| format!("failed to invoke git status: {}", e))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!("git status failed: {}", stderr.trim()));
            }
            let mut parts = output.stdout.split(|&b| b == 0).peekable();
            while let Some(raw) = parts.next() {
                if raw.len() < 4 {
                    continue;
                }
                let x = raw[0];
                let y = raw[1];
                let path_bytes = &raw[3..];
                // In `-z` porcelain format, renames and copies emit `XY NEW\0OLD\0`.
                if x == b'R' || x == b'C' {
                    let _ = parts.next();
                }
                if x == b'D' || y == b'D' {
                    continue;
                }
                let repo_rel = String::from_utf8_lossy(path_bytes);
                let abs = canonical_top.join(repo_rel.as_ref());
                if let Some(rel) = to_root_rel_swift(&abs, &canonical_root, root) {
                    found.insert(rel);
                }
            }
        }
        Some(git_ref) => {
            if git_ref.starts_with('-') {
                return Err(format!("invalid git ref `{}`", git_ref));
            }
            let output = Command::new("git")
                .arg("-C")
                .arg(root)
                .args([
                    "diff",
                    "--name-only",
                    "--diff-filter=ACMR",
                    "-z",
                    git_ref,
                    "--",
                ])
                .output()
                .map_err(|e| format!("failed to invoke git diff: {}", e))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!("git diff {} failed: {}", git_ref, stderr.trim()));
            }
            for raw in output.stdout.split(|&b| b == 0) {
                if raw.is_empty() {
                    continue;
                }
                let repo_rel = String::from_utf8_lossy(raw);
                let abs = canonical_top.join(repo_rel.as_ref());
                if let Some(rel) = to_root_rel_swift(&abs, &canonical_root, root) {
                    found.insert(rel);
                }
            }
        }
    }

    Ok(found.into_iter().collect())
}

fn push_swift_input(root: &Path, canonical_root: &Path, raw: &str, out: &mut BTreeSet<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return;
    }
    let path = Path::new(trimmed);
    if path.extension().is_none_or(|e| e != "swift") {
        return;
    }
    let rel = if path.is_absolute() {
        path.strip_prefix(canonical_root)
            .or_else(|_| path.strip_prefix(root))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| trimmed.replace('\\', "/"))
    } else {
        trimmed.replace('\\', "/")
    };
    out.insert(rel);
}

/// Internal lookup-injectable version of [`xcode_script_input_files`] for deterministic testing.
pub fn xcode_script_input_files_from<F>(root: &Path, get_var: F) -> Vec<String>
where
    F: Fn(&str) -> Option<String>,
{
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut found = BTreeSet::new();

    if let Some(count) = get_var("SCRIPT_INPUT_FILE_COUNT").and_then(|s| s.parse::<usize>().ok()) {
        for i in 0..count {
            let key = format!("SCRIPT_INPUT_FILE_{}", i);
            if let Some(val) = get_var(&key) {
                push_swift_input(root, &canonical_root, &val, &mut found);
            }
        }
    }

    if let Some(list_count) =
        get_var("SCRIPT_INPUT_FILE_LIST_COUNT").and_then(|s| s.parse::<usize>().ok())
    {
        for i in 0..list_count {
            let key = format!("SCRIPT_INPUT_FILE_LIST_{}", i);
            if let Some(list_path) = get_var(&key) {
                if let Ok(content) = fs::read_to_string(list_path.trim()) {
                    for line in content.lines() {
                        push_swift_input(root, &canonical_root, line, &mut found);
                    }
                }
            }
        }
    }

    found.into_iter().collect()
}

/// Reads Xcode Build Phase input file environment variables and returns `.swift` paths.
///
/// Supports both `SCRIPT_INPUT_FILE_COUNT` / `SCRIPT_INPUT_FILE_0..N` and
/// `SCRIPT_INPUT_FILE_LIST_COUNT` / `SCRIPT_INPUT_FILE_LIST_0..N` (`.xcfilelist`).
pub fn xcode_script_input_files(root: &Path) -> Vec<String> {
    xcode_script_input_files_from(root, |k| std::env::var(k).ok())
}
