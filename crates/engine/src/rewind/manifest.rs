use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeron_proto::{
    RewindCoverage, RewindFileAction, RewindFileCandidate, RewindFileStatus,
};

pub(crate) const MAX_CAS_BLOB_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const SCAN_DEADLINE: Duration = Duration::from_millis(1500);
pub(crate) const MAX_TURNS_KEPT: usize = 64;
pub(crate) const TURNS_FILE: &str = "turns.json";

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileEntry {
    pub size: u64,
    pub mtime_ns: i128,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default)]
    pub oversized: bool,
    #[serde(default)]
    pub symlink: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub files: BTreeMap<String, FileEntry>,
    pub coverage: RewindCoverageWire,
    pub scanned_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RewindCoverageWire {
    #[default]
    Full,
    Partial,
    None,
}

impl From<RewindCoverageWire> for RewindCoverage {
    fn from(value: RewindCoverageWire) -> Self {
        match value {
            RewindCoverageWire::Full => RewindCoverage::Full,
            RewindCoverageWire::Partial => RewindCoverage::Partial,
            RewindCoverageWire::None => RewindCoverage::None,
        }
    }
}

impl From<RewindCoverage> for RewindCoverageWire {
    fn from(value: RewindCoverage) -> Self {
        match value {
            RewindCoverage::Full => RewindCoverageWire::Full,
            RewindCoverage::Partial => RewindCoverageWire::Partial,
            RewindCoverage::None => RewindCoverageWire::None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TurnRecord {
    pub user_entry_id: String,
    pub root: String,
    pub started_at_ms: i64,
    #[serde(default)]
    pub ended_at_ms: Option<i64>,
    pub pre: Manifest,
    #[serde(default)]
    pub post: Option<Manifest>,
    pub coverage: RewindCoverageWire,
    #[serde(default)]
    pub overlapping_chats: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct PlannedFile {
    pub candidate: RewindFileCandidate,
    pub target_sha256: Option<String>,
    pub expected_live_sha256: Option<String>,
}

pub(crate) fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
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

fn wire_rel_path(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(p) => parts.push(p.to_str()?.to_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn mtime_ns(meta: &std::fs::Metadata) -> i128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0)
}

fn cas_blob_path(chat_dir: &Path, sha: &str) -> PathBuf {
    let prefix = if sha.len() >= 2 { &sha[..2] } else { "00" };
    chat_dir.join("cas").join(prefix).join(sha)
}

pub(crate) fn cas_read(chat_dir: &Path, sha: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(cas_blob_path(chat_dir, sha))
}

pub(crate) fn cas_exists(chat_dir: &Path, sha: &str) -> bool {
    cas_blob_path(chat_dir, sha).is_file()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(crate) fn hash_file_stream(path: &Path, max_bytes: u64) -> std::io::Result<Option<String>> {
    let meta = std::fs::symlink_metadata(path)?;
    if is_reparse_or_symlink(&meta) || !meta.file_type().is_file() || meta.len() > max_bytes {
        return Ok(None);
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(Some(out))
}

fn cas_store(chat_dir: &Path, bytes: &[u8]) -> std::io::Result<String> {
    let sha = sha256_hex(bytes);
    let dest = cas_blob_path(chat_dir, &sha);
    if dest.is_file() {
        return Ok(sha);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        use std::io::Write;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        let tmp_path = tmp.into_temp_path();
        if let Err(err) = super::restore::atomic_replace_file(tmp_path.as_ref(), &dest) {
            if dest.is_file() {
                let _ = tmp_path.close();
                return Ok(sha);
            }
            return Err(err);
        }
        std::mem::forget(tmp_path);
    }
    Ok(sha)
}

pub(crate) fn scan_manifest(
    chat_dir: &Path,
    root: &Path,
    prev: Option<&Manifest>,
    deadline: Duration,
    now_ms: i64,
) -> Manifest {
    let Ok(canonical_root) = std::fs::canonicalize(root) else {
        return Manifest {
            files: BTreeMap::new(),
            coverage: RewindCoverageWire::None,
            scanned_at_ms: now_ms,
        };
    };
    if !canonical_root.is_dir() {
        return Manifest {
            files: BTreeMap::new(),
            coverage: RewindCoverageWire::None,
            scanned_at_ms: now_ms,
        };
    }

    let scan_started_ns = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0);
    let safe_mtime_cutoff = scan_started_ns.saturating_sub(2_000_000_000);
    let end = Instant::now() + deadline;
    let mut files = BTreeMap::new();
    let mut partial = false;

    let mut builder = ignore::WalkBuilder::new(&canonical_root);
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
        if entry.file_type().is_some_and(|ft| ft.is_dir()) {
            let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if PRUNED_DIRS.iter().any(|skip| *skip == lower) {
                return false;
            }
        }
        true
    });

    for result in builder.build() {
        if Instant::now() >= end {
            partial = true;
            break;
        }
        let Ok(entry) = result else {
            partial = true;
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&canonical_root) else {
            continue;
        };
        let Some(rel_wire) = wire_rel_path(rel) else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            partial = true;
            continue;
        };
        if is_reparse_or_symlink(&meta) {
            files.insert(
                rel_wire,
                FileEntry {
                    size: 0,
                    mtime_ns: mtime_ns(&meta),
                    sha256: None,
                    oversized: false,
                    symlink: true,
                },
            );
            continue;
        }
        if !meta.file_type().is_file() {
            continue;
        }
        let size = meta.len();
        let mt = mtime_ns(&meta);
        if size > MAX_CAS_BLOB_BYTES {
            files.insert(
                rel_wire,
                FileEntry {
                    size,
                    mtime_ns: mt,
                    sha256: None,
                    oversized: true,
                    symlink: false,
                },
            );
            continue;
        }
        if let Some(prev_entry) = prev.and_then(|m| m.files.get(&rel_wire))
            && !prev_entry.symlink
            && !prev_entry.oversized
            && prev_entry.size == size
            && prev_entry.mtime_ns == mt
            && mt < safe_mtime_cutoff
            && let Some(ref sha) = prev_entry.sha256
            && cas_exists(chat_dir, sha)
        {
            files.insert(rel_wire, prev_entry.clone());
            continue;
        }
        match std::fs::read(entry.path()) {
            Ok(bytes) => match cas_store(chat_dir, &bytes) {
                Ok(sha) => {
                    files.insert(
                        rel_wire,
                        FileEntry {
                            size: bytes.len() as u64,
                            mtime_ns: mt,
                            sha256: Some(sha),
                            oversized: false,
                            symlink: false,
                        },
                    );
                }
                Err(_) => partial = true,
            },
            Err(_) => partial = true,
        }
    }

    Manifest {
        files,
        coverage: if partial {
            RewindCoverageWire::Partial
        } else {
            RewindCoverageWire::Full
        },
        scanned_at_ms: now_ms,
    }
}

pub(crate) fn load_turns(chat_dir: &Path) -> Vec<TurnRecord> {
    let path = chat_dir.join(TURNS_FILE);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub(crate) fn save_turns(chat_dir: &Path, turns: &mut Vec<TurnRecord>) -> std::io::Result<()> {
    if turns.len() > MAX_TURNS_KEPT {
        let drop_n = turns.len() - MAX_TURNS_KEPT;
        turns.drain(..drop_n);
        prune_unused_cas(chat_dir, turns);
    }
    super::gate::write_json_atomic(&chat_dir.join(TURNS_FILE), turns)
}

fn prune_unused_cas(chat_dir: &Path, turns: &[TurnRecord]) {
    let mut keep = BTreeSet::new();
    for t in turns {
        for e in t.pre.files.values() {
            if let Some(ref s) = e.sha256 {
                keep.insert(s.clone());
            }
        }
        if let Some(ref post) = t.post {
            for e in post.files.values() {
                if let Some(ref s) = e.sha256 {
                    keep.insert(s.clone());
                }
            }
        }
    }
    let cas_dir = chat_dir.join("cas");
    let Ok(buckets) = std::fs::read_dir(&cas_dir) else {
        return;
    };
    for bucket in buckets.flatten() {
        let Ok(items) = std::fs::read_dir(bucket.path()) else {
            continue;
        };
        for item in items.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) {
                let _ = std::fs::remove_file(item.path());
            }
        }
    }
}

pub(crate) fn compute_file_candidates(
    chat_dir: &Path,
    turns: &[TurnRecord],
    cut_start_idx: usize,
    root: &Path,
) -> (Vec<PlannedFile>, RewindCoverage, bool) {
    if cut_start_idx >= turns.len() {
        return (Vec::new(), RewindCoverage::None, false);
    }
    let slice = &turns[cut_start_idx..];
    let first = &slice[0];
    let last = &slice[slice.len() - 1];

    let mut coverage = first.coverage;
    let mut overlap_warning = false;
    let mut changed_paths = BTreeSet::new();
    for t in slice {
        if !t.overlapping_chats.is_empty() {
            overlap_warning = true;
        }
        if matches!(t.coverage, RewindCoverageWire::Partial)
            && !matches!(coverage, RewindCoverageWire::None)
        {
            coverage = RewindCoverageWire::Partial;
        } else if matches!(t.coverage, RewindCoverageWire::None) {
            coverage = RewindCoverageWire::None;
        }
        let Some(ref post) = t.post else {
            coverage = RewindCoverageWire::Partial;
            continue;
        };
        if matches!(post.coverage, RewindCoverageWire::Partial)
            && !matches!(coverage, RewindCoverageWire::None)
        {
            coverage = RewindCoverageWire::Partial;
        }
        for (p, pre_entry) in &t.pre.files {
            if post.files.get(p) != Some(pre_entry) {
                changed_paths.insert(p.clone());
            }
        }
        for (p, post_entry) in &post.files {
            if t.pre.files.get(p) != Some(post_entry) {
                changed_paths.insert(p.clone());
            }
        }
    }

    let last_post = last.post.as_ref();
    let pre_partial = first.pre.coverage != RewindCoverageWire::Full;
    let post_partial = last_post.is_none_or(|m| m.coverage != RewindCoverageWire::Full);
    let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    // Also detect files edited directly on disk after the last recorded turn.
    let mut out = Vec::new();
    for path in changed_paths {
        let pre_entry = first.pre.files.get(&path);
        let post_entry = last_post.and_then(|m| m.files.get(&path));
        if pre_entry == post_entry {
            continue;
        }

        let mut action = match (pre_entry, post_entry) {
            (Some(_), Some(_)) => RewindFileAction::Restore,
            (None, Some(_)) => RewindFileAction::Delete,
            (Some(_), None) => RewindFileAction::Recreate,
            (None, None) => continue,
        };

        let mut chain_broken = false;
        for pair in slice.windows(2) {
            let a_post = pair[0].post.as_ref().and_then(|m| m.files.get(&path));
            let b_pre = pair[1].pre.files.get(&path);
            if a_post != b_pre {
                chain_broken = true;
                break;
            }
        }

        let live_path = canonical_root.join(&path);
        let live_meta = std::fs::symlink_metadata(&live_path).ok();
        let live_symlink = live_meta.as_ref().is_some_and(is_reparse_or_symlink);
        let live_oversized = live_meta
            .as_ref()
            .is_some_and(|m| m.file_type().is_file() && m.len() > MAX_CAS_BLOB_BYTES);

        let target_sha256 = pre_entry.and_then(|e| e.sha256.clone());
        let expected_live_sha256 = post_entry.and_then(|e| e.sha256.clone());

        let mut partial_conflict: Option<String> = None;
        if action == RewindFileAction::Delete && pre_partial {
            if let Some(m) = live_meta.as_ref()
                && mtime_ns(m) < (first.started_at_ms as i128) * 1_000_000
            {
                continue;
            }
            partial_conflict = Some("pre-turn scan was partial; verify before deleting".to_owned());
        } else if action == RewindFileAction::Recreate && post_partial {
            if let Some(m) = live_meta.as_ref()
                && m.file_type().is_file()
                && !live_symlink
                && !live_oversized
            {
                let live_sha = hash_file_stream(&live_path, MAX_CAS_BLOB_BYTES).ok().flatten();
                if live_sha == target_sha256 {
                    continue;
                }
                action = RewindFileAction::Restore;
                partial_conflict = Some("post-turn scan was partial; file changed on disk".to_owned());
            } else if live_meta.is_none() {
                partial_conflict = Some("post-turn scan was partial; verify before recreating".to_owned());
            }
        }

        let pre_unsupported = pre_entry
            .is_some_and(|e| e.symlink || e.oversized || e.sha256.as_deref().is_none_or(|s| !cas_exists(chat_dir, s)));
        let post_unsupported = post_entry.is_some_and(|e| e.symlink || e.oversized);

        let (status, default_selected, reason) = if live_symlink || pre_unsupported || post_unsupported || live_oversized {
            (
                RewindFileStatus::Unsupported,
                false,
                Some("symlink, oversized, or missing snapshot".to_owned()),
            )
        } else if let Some(msg) = partial_conflict {
            (RewindFileStatus::Conflict, false, Some(msg))
        } else if overlap_warning {
            (
                RewindFileStatus::Overlap,
                false,
                Some("another chat modified this workspace concurrently".to_owned()),
            )
        } else if chain_broken {
            (
                RewindFileStatus::Conflict,
                false,
                Some("modified between turns".to_owned()),
            )
        } else {
            let live_sha = match &live_meta {
                Some(m) if m.file_type().is_file() => {
                    hash_file_stream(&live_path, MAX_CAS_BLOB_BYTES).ok().flatten()
                }
                _ => None,
            };
            if live_sha != expected_live_sha256 {
                (
                    RewindFileStatus::Conflict,
                    false,
                    Some("modified since turn".to_owned()),
                )
            } else {
                (RewindFileStatus::Clean, true, None)
            }
        };

        out.push(PlannedFile {
            candidate: RewindFileCandidate {
                path,
                action,
                status,
                default_selected,
                reason,
                size_bytes: pre_entry.or(post_entry).map(|e| e.size),
            },
            target_sha256,
            expected_live_sha256,
        });
    }

    (out, coverage.into(), overlap_warning)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_scans_do_not_emit_false_positive_deletes_or_recreates() {
        let dir = tempfile::tempdir().unwrap();
        let chat_dir = dir.path().join("chat");
        let root = dir.path().join("ws");
        std::fs::create_dir_all(&root).unwrap();

        let untouched_old = root.join("old.txt");
        let old_file = std::fs::File::create(&untouched_old).unwrap();
        {
            use std::io::Write;
            (&old_file).write_all(b"old-content").unwrap();
        }
        old_file
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        drop(old_file);
        let old_meta = std::fs::symlink_metadata(&untouched_old).unwrap();
        let old_sha = cas_store(&chat_dir, b"old-content").unwrap();

        let untouched_keep = root.join("keep.txt");
        std::fs::write(&untouched_keep, b"keep-content").unwrap();
        let keep_meta = std::fs::symlink_metadata(&untouched_keep).unwrap();
        let keep_sha = cas_store(&chat_dir, b"keep-content").unwrap();

        let changed_path = root.join("changed.txt");
        std::fs::write(&changed_path, b"after").unwrap();
        let changed_meta = std::fs::symlink_metadata(&changed_path).unwrap();
        let changed_after_sha = cas_store(&chat_dir, b"after").unwrap();

        let started_at_ms = (mtime_ns(&changed_meta) / 1_000_000) as i64 - 10_000;
        let mut pre_files = BTreeMap::new();
        pre_files.insert(
            "keep.txt".to_owned(),
            FileEntry {
                size: keep_meta.len(),
                mtime_ns: mtime_ns(&keep_meta),
                sha256: Some(keep_sha),
                oversized: false,
                symlink: false,
            },
        );
        let mut post_files = BTreeMap::new();
        post_files.insert(
            "old.txt".to_owned(),
            FileEntry {
                size: old_meta.len(),
                mtime_ns: mtime_ns(&old_meta),
                sha256: Some(old_sha),
                oversized: false,
                symlink: false,
            },
        );
        post_files.insert(
            "changed.txt".to_owned(),
            FileEntry {
                size: changed_meta.len(),
                mtime_ns: mtime_ns(&changed_meta),
                sha256: Some(changed_after_sha),
                oversized: false,
                symlink: false,
            },
        );
        let turns = vec![TurnRecord {
            user_entry_id: "u1".to_owned(),
            root: root.to_string_lossy().into_owned(),
            started_at_ms,
            ended_at_ms: Some(started_at_ms + 100),
            pre: Manifest {
                files: pre_files,
                coverage: RewindCoverageWire::Partial,
                scanned_at_ms: started_at_ms,
            },
            post: Some(Manifest {
                files: post_files,
                coverage: RewindCoverageWire::Partial,
                scanned_at_ms: started_at_ms + 100,
            }),
            coverage: RewindCoverageWire::Partial,
            overlapping_chats: Vec::new(),
        }];

        let (planned, cov, _) = compute_file_candidates(&chat_dir, &turns, 0, &root);
        assert_eq!(cov, RewindCoverage::Partial);
        assert!(planned.iter().all(|p| p.candidate.path != "old.txt"));
        assert!(planned.iter().all(|p| p.candidate.path != "keep.txt"));
        let ch = planned.iter().find(|p| p.candidate.path == "changed.txt").unwrap();
        assert_eq!(ch.candidate.status, RewindFileStatus::Conflict);
        assert!(!ch.candidate.default_selected);
    }
}
