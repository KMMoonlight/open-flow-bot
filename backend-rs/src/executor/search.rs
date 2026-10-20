use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    "dist",
    "build",
];
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES_SCANNED: usize = 50_000;
const MAX_DEPTH: usize = 32;
const MAX_LINE_CHARS: usize = 500;

fn walk_files(
    root: &Path,
    visit: &mut dyn FnMut(&Path, &Path) -> bool,
) -> std::io::Result<(usize, bool)> {
    let mut scanned = 0usize;
    let complete = if root.is_file() {
        scanned = 1;
        visit(root, root)
    } else {
        walk_dir(root, root, 0, &mut scanned, visit)?
    };
    Ok((scanned, complete))
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    scanned: &mut usize,
    visit: &mut dyn FnMut(&Path, &Path) -> bool,
) -> std::io::Result<bool> {
    if depth > MAX_DEPTH {
        return Ok(false);
    }
    let mut entries: Vec<_> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().collect(),
        Err(_) => return Ok(true),
    };
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        // Never follow symlinks: they could point outside the workspace even
        // though the requested root itself was canonicalized.
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if SKIP_DIRS.contains(&name.as_ref()) {
                continue;
            }
            if !walk_dir(root, &path, depth + 1, scanned, visit)? {
                return Ok(false);
            }
        } else if file_type.is_file() {
            *scanned += 1;
            if *scanned > MAX_FILES_SCANNED {
                return Ok(false);
            }
            if !visit(root, &path) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn relative(root: &Path, path: &Path) -> String {
    if path == root {
        return path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
    }
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn compile_glob(pattern: &str) -> Result<Regex, String> {
    let pattern = pattern.trim().trim_start_matches("./");
    if pattern.is_empty() {
        return Err("pattern is required".into());
    }
    let has_slash = pattern.contains('/');
    let mut out = String::from("^");
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    if chars.peek() == Some(&'/') {
                        chars.next();
                        out.push_str("(?:.*/)?");
                    } else {
                        out.push_str(".*");
                    }
                } else {
                    out.push_str("[^/]*");
                }
            }
            '?' => out.push_str("[^/]"),
            '/' => out.push('/'),
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    if !has_slash {
        out.insert_str(1, "(?:.*/)?");
    }
    out.push('$');
    Regex::new(&out).map_err(|error| error.to_string())
}

/// Recursive literal or regex search under `root`. Returns paths relative to
/// the search root so results stay meaningful inside the user's workspace.
pub fn search(
    root: PathBuf,
    pattern: String,
    regex: bool,
    glob: Option<String>,
    case_sensitive: bool,
    max_results: usize,
) -> Result<Value, String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err("pattern is required".into());
    }
    let matcher = if regex {
        pattern.to_string()
    } else {
        regex::escape(pattern)
    };
    let matcher = RegexBuilder::new(&matcher)
        .case_insensitive(!case_sensitive)
        .build()
        .map_err(|error| format!("invalid regex: {error}"))?;
    let glob = glob
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(compile_glob)
        .transpose()?;
    let max_results = max_results.clamp(1, 500);
    let mut results: Vec<Value> = vec![];
    let mut truncated = false;
    let (scanned, complete) = walk_files(&root, &mut |root, path| {
        if let Some(glob) = &glob {
            if !glob.is_match(&relative(root, path)) {
                return true;
            }
        }
        let Ok(metadata) = std::fs::metadata(path) else {
            return true;
        };
        if metadata.len() > MAX_FILE_BYTES {
            return true;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return true;
        };
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            return true;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (index, line) in text.lines().enumerate() {
            if !matcher.is_match(line) {
                continue;
            }
            results.push(json!({
                "path": relative(root, path),
                "line": index + 1,
                "text": line.chars().take(MAX_LINE_CHARS).collect::<String>(),
            }));
            if results.len() >= max_results {
                truncated = true;
                return false;
            }
        }
        true
    })
    .map_err(|error| error.to_string())?;
    if !complete && results.len() < max_results {
        truncated = true;
    }
    Ok(json!({
        "results": results,
        "truncated": truncated,
        "files_scanned": scanned,
    }))
}

/// Glob paths under `root`, matching against the path relative to the root.
pub fn glob(root: PathBuf, pattern: String, max_results: usize) -> Result<Value, String> {
    let matcher = compile_glob(&pattern)?;
    let max_results = max_results.clamp(1, 1_000);
    let mut matches: Vec<String> = vec![];
    let mut truncated = false;
    let (scanned, complete) = walk_files(&root, &mut |root, path| {
        let rel = relative(root, path);
        if matcher.is_match(&rel) {
            matches.push(rel);
            if matches.len() >= max_results {
                truncated = true;
                return false;
            }
        }
        true
    })
    .map_err(|error| error.to_string())?;
    if !complete && matches.len() < max_results {
        truncated = true;
    }
    matches.sort();
    Ok(json!({
        "matches": matches,
        "truncated": truncated,
        "files_scanned": scanned,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_star_and_double_star() {
        let matcher = compile_glob("**/*.rs").unwrap();
        assert!(matcher.is_match("src/main.rs"));
        assert!(matcher.is_match("main.rs"));
        assert!(!matcher.is_match("src/main.py"));

        let matcher = compile_glob("notes/*.txt").unwrap();
        assert!(matcher.is_match("notes/a.txt"));
        assert!(!matcher.is_match("notes/deep/a.txt"));
    }

    #[test]
    fn basename_glob_matches_any_depth() {
        let matcher = compile_glob("*.md").unwrap();
        assert!(matcher.is_match("README.md"));
        assert!(matcher.is_match("docs/README.md"));
        assert!(!matcher.is_match("docs/README.md.bak"));
    }
}
