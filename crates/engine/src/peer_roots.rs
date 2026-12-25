use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zeron_proto::{FindPeerFileResponse, PeerFileMatch};

use crate::workspace_files::WorkspaceFilesError;

pub(crate) const PEER_ROOT_PREFIX: &str = "peer-root:";
pub(crate) const CONFIG_FILE: &str = "peer-search-roots.json";
pub(crate) const DEFAULT_SEARCH_LIMIT: usize = 50;
pub(crate) const MAX_SEARCH_LIMIT: usize = 200;
pub(crate) const DEFAULT_SEARCH_DEADLINE: Duration = Duration::from_secs(4);
const MAX_QUERY_CHARS: usize = 260;

const PRUNED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    "dist",
];

#[derive(Debug, Clone)]
pub(crate) struct ResolvedPeerRoot {
    pub id: String,
    pub label: String,
    pub root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct PeerRootsConfig {
    #[serde(default)]
    roots: Vec<PeerRootEntry>,
}

#[derive(Debug, Deserialize, Serialize)]
struct PeerRootEntry {
    id: String,
    #[serde(default)]
    label: String,
    path: String,
}

fn valid_root_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

pub(crate) fn is_sensitive_peer_path(rel: &Path) -> bool {
    for component in rel.components() {
        if let Component::Normal(part) = component {
            let Some(name) = part.to_str() else {
                return true;
            };
            let lower = name.to_ascii_lowercase();
            if lower == ".git"
                || lower == ".env"
                || lower.starts_with(".env.")
                || lower == "id_rsa"
                || lower == "id_ed25519"
                || lower == "credentials.json"
                || lower == "secrets.json"
                || lower == "token.json"
                || lower.ends_with(".pem")
                || lower.ends_with(".key")
                || lower.ends_with(".pfx")
                || lower.ends_with(".p12")
                || lower.ends_with(".jks")
                || lower.ends_with(".session")
            {
                return true;
            }
        }
    }
    false
}

fn load_config_roots(data_dir: &Path) -> Result<Option<Vec<ResolvedPeerRoot>>, WorkspaceFilesError> {
    let config_path = data_dir.join(CONFIG_FILE);
    let raw = match std::fs::read_to_string(&config_path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(WorkspaceFilesError::Io(format!(
                "failed to read {CONFIG_FILE}: {err}"
            )));
        }
    };
    let parsed: PeerRootsConfig = serde_json::from_str(&raw).map_err(|err| {
        WorkspaceFilesError::Io(format!("invalid {CONFIG_FILE}: {err}"))
    })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in parsed.roots {
        if !valid_root_id(&entry.id) {
            tracing::warn!(id = %entry.id, "peer search root skipped: invalid id");
            continue;
        }
        if !seen.insert(entry.id.clone()) {
            tracing::warn!(id = %entry.id, "peer search root skipped: duplicate id");
            continue;
        }
        let path = PathBuf::from(entry.path.trim());
        if !path.is_absolute() {
            tracing::warn!(id = %entry.id, path = %entry.path, "peer search root skipped: path not absolute");
            continue;
        }
        let canonical = match std::fs::canonicalize(&path) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!(id = %entry.id, path = %entry.path, error = %err, "peer search root skipped: unavailable");
                continue;
            }
        };
        if !canonical.is_dir() {
            tracing::warn!(id = %entry.id, path = %entry.path, "peer search root skipped: not a directory");
            continue;
        }
        let label = if entry.label.trim().is_empty() {
            canonical
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| entry.id.clone())
        } else {
            entry.label.trim().to_owned()
        };
        out.push(ResolvedPeerRoot {
            id: entry.id,
            label,
            root: canonical,
        });
    }
    Ok(Some(out))
}

pub(crate) fn resolve_peer_root(
    data_dir: &Path,
    root_id: &str,
) -> Result<ResolvedPeerRoot, WorkspaceFilesError> {
    if !valid_root_id(root_id) {
        return Err(WorkspaceFilesError::BadParams(
            "invalid peer search root id".into(),
        ));
    }
    let Some(roots) = load_config_roots(data_dir)? else {
        return Err(WorkspaceFilesError::NotFound(
            "peer search roots are not configured on this device".into(),
        ));
    };
    let found = roots
        .into_iter()
        .find(|r| r.id == root_id)
        .ok_or_else(|| WorkspaceFilesError::NotFound("peer search root not found".into()))?;
    let canonical = std::fs::canonicalize(&found.root)
        .map_err(|err| WorkspaceFilesError::Io(format!("peer root unavailable: {err}")))?;
    if !canonical.is_dir() {
        return Err(WorkspaceFilesError::Authorization(
            "peer root is no longer a directory".into(),
        ));
    }
    Ok(ResolvedPeerRoot {
        id: found.id,
        label: found.label,
        root: canonical,
    })
}

fn validate_query(name: &str) -> Result<Vec<String>, WorkspaceFilesError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(WorkspaceFilesError::BadParams("file name is empty".into()));
    }
    if trimmed.chars().count() > MAX_QUERY_CHARS {
        return Err(WorkspaceFilesError::BadParams(
            "file name is too long".into(),
        ));
    }
    if trimmed.chars().any(char::is_control) || trimmed.contains(':') {
        return Err(WorkspaceFilesError::BadParams(
            "file name contains invalid characters".into(),
        ));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(WorkspaceFilesError::BadParams(
            "peer search query must be a relative file name or suffix".into(),
        ));
    }
    let normalized = trimmed.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(WorkspaceFilesError::BadParams(
                "peer search query must not contain '..'".into(),
            ));
        }
        parts.push(part.to_ascii_lowercase());
    }
    if parts.is_empty() {
        return Err(WorkspaceFilesError::BadParams("file name is empty".into()));
    }
    Ok(parts)
}

fn display_root_path(root: &Path) -> String {
    let raw = root.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw.into_owned()
    }
}

fn wire_rel_path(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?.to_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn is_backup_path(rel_lower: &str) -> bool {
    rel_lower.starts_with("backups/")
        || rel_lower.starts_with("backup/")
        || rel_lower.contains("/backups/")
        || rel_lower.contains("/backup/")
}

pub(crate) fn find_peer_file(
    data_dir: &Path,
    name: &str,
    limit: Option<u32>,
    deadline: Duration,
) -> Result<FindPeerFileResponse, WorkspaceFilesError> {
    let query_parts = validate_query(name)?;
    let target_basename = query_parts.last().cloned().unwrap_or_default();
    let cap = limit
        .map(|n| n as usize)
        .unwrap_or(DEFAULT_SEARCH_LIMIT)
        .clamp(1, MAX_SEARCH_LIMIT);

    let Some(roots) = load_config_roots(data_dir)? else {
        return Ok(FindPeerFileResponse {
            configured: false,
            complete: true,
            matches: Vec::new(),
        });
    };

    let end = Instant::now() + deadline;
    let mut matches = Vec::new();
    let mut complete = true;

    'roots: for root in &roots {
        let root_display = display_root_path(&root.root);
        let mut builder = ignore::WalkBuilder::new(&root.root);
        builder
            .follow_links(false)
            .hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true);
        builder.filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.path_is_symlink() {
                return false;
            }
            if entry.file_type().is_some_and(|ft| ft.is_dir()) {
                let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if PRUNED_DIRS.iter().any(|skip| *skip == name_lower) {
                    return false;
                }
            }
            true
        });

        for result in builder.build() {
            if Instant::now() >= end {
                complete = false;
                break 'roots;
            }
            let Ok(entry) = result else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let entry_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if entry_name != target_basename {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if is_reparse_or_symlink(&meta) || !meta.file_type().is_file() {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&root.root) else {
                continue;
            };
            if is_sensitive_peer_path(rel) {
                continue;
            }
            let Some(rel_wire) = wire_rel_path(rel) else {
                continue;
            };
            if query_parts.len() > 1 {
                let rel_parts: Vec<String> = rel_wire
                    .split('/')
                    .map(|p| p.to_ascii_lowercase())
                    .collect();
                if rel_parts.len() < query_parts.len()
                    || !rel_parts[rel_parts.len() - query_parts.len()..]
                        .iter()
                        .zip(query_parts.iter())
                        .all(|(a, b)| a == b)
                {
                    continue;
                }
            }
            let Ok(canonical) = std::fs::canonicalize(entry.path()) else {
                continue;
            };
            if !canonical.starts_with(&root.root) {
                continue;
            }
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if matches.len() >= cap {
                complete = false;
                break 'roots;
            }
            matches.push(PeerFileMatch {
                root_id: root.id.clone(),
                root_label: root.label.clone(),
                root_path: root_display.clone(),
                rel_path: rel_wire,
                size: meta.len(),
                mtime_ms,
            });
        }
    }

    matches.sort_by(|a, b| {
        let a_low = a.rel_path.to_ascii_lowercase();
        let b_low = b.rel_path.to_ascii_lowercase();
        let a_bak = is_backup_path(&a_low);
        let b_bak = is_backup_path(&b_low);
        let a_depth = a.rel_path.matches('/').count();
        let b_depth = b.rel_path.matches('/').count();
        a_bak
            .cmp(&b_bak)
            .then_with(|| a_depth.cmp(&b_depth))
            .then_with(|| b.mtime_ms.cmp(&a.mtime_ms))
            .then_with(|| a_low.cmp(&b_low))
    });

    Ok(FindPeerFileResponse {
        configured: true,
        complete,
        matches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_config(data_dir: &Path, roots: serde_json::Value) {
        std::fs::create_dir_all(data_dir).unwrap();
        let body = serde_json::json!({ "roots": roots });
        std::fs::write(data_dir.join(CONFIG_FILE), body.to_string()).unwrap();
    }

    #[test]
    fn missing_config_reports_unconfigured() {
        let dir = tempfile::tempdir().unwrap();
        let res = find_peer_file(dir.path(), "extraction.py", None, DEFAULT_SEARCH_DEADLINE)
            .unwrap();
        assert!(!res.configured);
        assert!(res.complete);
        assert!(res.matches.is_empty());
    }

    #[test]
    fn finds_exact_basename_ranks_non_backup_and_filters_sensitive() {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src")).unwrap();
        std::fs::create_dir_all(root.path().join("backups/old")).unwrap();
        std::fs::create_dir_all(root.path().join(".env")).unwrap();
        std::fs::write(root.path().join("src/extraction.py"), b"print('src')\n").unwrap();
        std::fs::write(
            root.path().join("backups/old/extraction.py"),
            b"print('bak')\n",
        )
        .unwrap();
        std::fs::write(root.path().join(".env/extraction.py"), b"SECRET=1\n").unwrap();
        std::fs::write(root.path().join("src/.env"), b"SECRET=1\n").unwrap();
        std::fs::write(root.path().join("server.key"), b"key").unwrap();
        std::fs::write(root.path().join("other.py"), b"x").unwrap();

        write_config(
            data.path(),
            serde_json::json!([
                { "id": "shared-repo", "label": "SharedRepo", "path": root.path().to_string_lossy() },
                { "id": "bad id!", "label": "Bad", "path": root.path().to_string_lossy() }
            ]),
        );

        let res =
            find_peer_file(data.path(), "EXTRACTION.PY", Some(10), DEFAULT_SEARCH_DEADLINE)
                .unwrap();
        assert!(res.configured);
        assert!(res.complete);
        assert_eq!(res.matches.len(), 2);
        assert_eq!(res.matches[0].root_id, "shared-repo");
        assert_eq!(res.matches[0].rel_path, "src/extraction.py");
        assert_eq!(res.matches[1].rel_path, "backups/old/extraction.py");

        let suffix =
            find_peer_file(data.path(), "src\\extraction.py", None, DEFAULT_SEARCH_DEADLINE)
                .unwrap();
        assert_eq!(suffix.matches.len(), 1);
        assert_eq!(suffix.matches[0].rel_path, "src/extraction.py");

        let capped =
            find_peer_file(data.path(), "extraction.py", Some(1), DEFAULT_SEARCH_DEADLINE)
                .unwrap();
        assert!(!capped.complete);
        assert_eq!(capped.matches.len(), 1);

        assert!(is_sensitive_peer_path(Path::new(".env")));
        assert!(is_sensitive_peer_path(Path::new("sub/.env.local")));
        assert!(is_sensitive_peer_path(Path::new("certs/a.pem")));
        assert!(is_sensitive_peer_path(Path::new("tg/bot.session")));
        assert!(is_sensitive_peer_path(Path::new("credentials.json")));
        assert!(!is_sensitive_peer_path(Path::new("src/extraction.py")));
        assert!(find_peer_file(data.path(), "../extraction.py", None, DEFAULT_SEARCH_DEADLINE).is_err());
        assert!(find_peer_file(data.path(), "C:\\extraction.py", None, DEFAULT_SEARCH_DEADLINE).is_err());
    }

    #[test]
    fn symlink_escape_is_blocked_from_search() {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("extraction.py");
        std::fs::write(&secret, b"outside").unwrap();
        let link_path = root.path().join("escape.py");
        let dir_link = root.path().join("extdir");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&secret, &link_path).is_ok()
            && std::os::unix::fs::symlink(outside.path(), &dir_link).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&secret, &link_path).is_ok()
            && std::os::windows::fs::symlink_dir(outside.path(), &dir_link).is_ok();

        write_config(
            data.path(),
            serde_json::json!([{ "id": "r1", "label": "R1", "path": root.path().to_string_lossy() }]),
        );

        let res =
            find_peer_file(data.path(), "extraction.py", None, DEFAULT_SEARCH_DEADLINE).unwrap();
        assert!(res.matches.is_empty(), "linked={linked}");
    }
}
