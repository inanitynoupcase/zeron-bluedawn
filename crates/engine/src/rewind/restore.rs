use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use zeron_proto::{RewindFileAction, RewindSkippedFile};

use super::manifest::{MAX_CAS_BLOB_BYTES, PlannedFile, cas_read, hash_file_stream, is_reparse_or_symlink, sha256_hex};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UndoFileRecord {
    pub path: String,
    pub action: RewindFileAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_rel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_rewind_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_rewind_sha256: Option<String>,
}

pub(crate) struct RestoreOutcome {
    pub restored: Vec<String>,
    pub skipped: Vec<RewindSkippedFile>,
    pub undo_records: Vec<UndoFileRecord>,
}

pub(crate) fn atomic_replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::rename(source, target)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let mut src_w: Vec<u16> = source.as_os_str().encode_wide().collect();
        src_w.push(0);
        let mut dst_w: Vec<u16> = target.as_os_str().encode_wide().collect();
        dst_w.push(0);
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::fs::rename(source, target)
    }
}

fn verify_contained_target(canonical_root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err("path must be relative".into());
    }
    let mut cur = canonical_root.to_path_buf();
    let components: Vec<_> = rel_path.components().collect();
    if components.is_empty() {
        return Err("empty path".into());
    }
    for (idx, c) in components.iter().enumerate() {
        match c {
            Component::Normal(seg) => {
                if seg.to_string_lossy().eq_ignore_ascii_case(".git") {
                    return Err(".git paths are not allowed".into());
                }
                cur.push(seg);
                if let Ok(meta) = std::fs::symlink_metadata(&cur) {
                    if is_reparse_or_symlink(&meta) {
                        return Err("symlink or junction blocked".into());
                    }
                    if idx + 1 < components.len() && !meta.file_type().is_dir() {
                        return Err("parent is not a directory".into());
                    }
                }
            }
            _ => return Err("invalid path component".into()),
        }
    }
    if !cur.starts_with(canonical_root) {
        return Err("path escaped workspace root".into());
    }
    Ok(cur)
}

fn probe_writable_with_retry(target: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    let mut last_err = String::new();
    for attempt in 0..3 {
        match std::fs::OpenOptions::new().read(true).write(true).open(target) {
            Ok(_) => return Ok(()),
            Err(err) => {
                last_err = err.to_string();
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
            }
        }
    }
    Err(format!("file is locked or unwritable: {last_err}"))
}

fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target has no parent")
    })?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    let tmp_path = tmp.into_temp_path();
    atomic_replace_file(tmp_path.as_ref(), target)?;
    std::mem::forget(tmp_path);
    Ok(())
}

pub(crate) fn apply_file_restores(
    chat_dir: &Path,
    op_id: &str,
    root: &Path,
    selected: &[PlannedFile],
) -> RestoreOutcome {
    let canonical_root = match std::fs::canonicalize(root) {
        Ok(r) => r,
        Err(err) => {
            return RestoreOutcome {
                restored: Vec::new(),
                skipped: selected
                    .iter()
                    .map(|p| RewindSkippedFile {
                        path: p.candidate.path.clone(),
                        reason: format!("workspace unavailable: {err}"),
                    })
                    .collect(),
                undo_records: Vec::new(),
            };
        }
    };
    let undo_dir = chat_dir.join("undo").join(op_id);
    let mut restored = Vec::new();
    let mut skipped = Vec::new();
    let mut undo_records = Vec::new();

    for (idx, plan) in selected.iter().enumerate() {
        let rel = &plan.candidate.path;
        let target = match verify_contained_target(&canonical_root, rel) {
            Ok(p) => p,
            Err(reason) => {
                skipped.push(RewindSkippedFile {
                    path: rel.clone(),
                    reason,
                });
                continue;
            }
        };

        let live_sha = if target.exists() {
            match hash_file_stream(&target, MAX_CAS_BLOB_BYTES) {
                Ok(h) => h,
                Err(err) => {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: format!("cannot read live file: {err}"),
                    });
                    continue;
                }
            }
        } else {
            None
        };

        if matches!(
            plan.candidate.status,
            zeron_proto::RewindFileStatus::Clean
        ) && live_sha != plan.expected_live_sha256
        {
            skipped.push(RewindSkippedFile {
                path: rel.clone(),
                reason: "changed since preview".into(),
            });
            continue;
        }

        if let Err(reason) = probe_writable_with_retry(&target) {
            skipped.push(RewindSkippedFile {
                path: rel.clone(),
                reason,
            });
            continue;
        }

        let backup_rel = if target.exists() {
            let name = format!("{idx:04}.bak");
            let dest = undo_dir.join(&name);
            let _ = std::fs::create_dir_all(&undo_dir);
            match std::fs::copy(&target, &dest) {
                Ok(_) => Some(name),
                Err(err) => {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: format!("cannot stage undo backup: {err}"),
                    });
                    continue;
                }
            }
        } else {
            None
        };

        match plan.candidate.action {
            RewindFileAction::Restore => {
                let Some(ref sha) = plan.target_sha256 else {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: "missing snapshot hash".into(),
                    });
                    continue;
                };
                let bytes = match cas_read(chat_dir, sha) {
                    Ok(b) => b,
                    Err(err) => {
                        skipped.push(RewindSkippedFile {
                            path: rel.clone(),
                            reason: format!("missing snapshot blob: {err}"),
                        });
                        continue;
                    }
                };
                if let Err(err) = write_bytes_atomic(&target, &bytes) {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: format!("restore failed: {err}"),
                    });
                    continue;
                }
                undo_records.push(UndoFileRecord {
                    path: rel.clone(),
                    action: RewindFileAction::Restore,
                    backup_rel,
                    pre_rewind_sha256: live_sha,
                    post_rewind_sha256: Some(sha256_hex(&bytes)),
                });
                restored.push(rel.clone());
            }
            RewindFileAction::Recreate => {
                if target.exists() {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: "destination already exists".into(),
                    });
                    continue;
                }
                let Some(ref sha) = plan.target_sha256 else {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: "missing snapshot hash".into(),
                    });
                    continue;
                };
                let bytes = match cas_read(chat_dir, sha) {
                    Ok(b) => b,
                    Err(err) => {
                        skipped.push(RewindSkippedFile {
                            path: rel.clone(),
                            reason: format!("missing snapshot blob: {err}"),
                        });
                        continue;
                    }
                };
                if let Err(err) = write_bytes_atomic(&target, &bytes) {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: format!("recreate failed: {err}"),
                    });
                    continue;
                }
                undo_records.push(UndoFileRecord {
                    path: rel.clone(),
                    action: RewindFileAction::Recreate,
                    backup_rel: None,
                    pre_rewind_sha256: None,
                    post_rewind_sha256: Some(sha256_hex(&bytes)),
                });
                restored.push(rel.clone());
            }
            RewindFileAction::Delete => {
                if !target.exists() {
                    undo_records.push(UndoFileRecord {
                        path: rel.clone(),
                        action: RewindFileAction::Delete,
                        backup_rel: None,
                        pre_rewind_sha256: None,
                        post_rewind_sha256: None,
                    });
                    restored.push(rel.clone());
                    continue;
                }
                if let Err(err) = std::fs::remove_file(&target) {
                    skipped.push(RewindSkippedFile {
                        path: rel.clone(),
                        reason: format!("remove failed: {err}"),
                    });
                    continue;
                }
                undo_records.push(UndoFileRecord {
                    path: rel.clone(),
                    action: RewindFileAction::Delete,
                    backup_rel,
                    pre_rewind_sha256: live_sha,
                    post_rewind_sha256: None,
                });
                restored.push(rel.clone());
            }
        }
    }

    RestoreOutcome {
        restored,
        skipped,
        undo_records,
    }
}

pub(crate) fn apply_undo_files(
    chat_dir: &Path,
    op_id: &str,
    root: &Path,
    records: &[UndoFileRecord],
) -> (Vec<String>, Vec<RewindSkippedFile>) {
    let Ok(canonical_root) = std::fs::canonicalize(root) else {
        return (
            Vec::new(),
            records
                .iter()
                .map(|r| RewindSkippedFile {
                    path: r.path.clone(),
                    reason: "workspace unavailable".into(),
                })
                .collect(),
        );
    };
    let undo_dir = chat_dir.join("undo").join(op_id);
    let mut restored = Vec::new();
    let mut skipped = Vec::new();

    for rec in records {
        let target = match verify_contained_target(&canonical_root, &rec.path) {
            Ok(p) => p,
            Err(reason) => {
                skipped.push(RewindSkippedFile {
                    path: rec.path.clone(),
                    reason,
                });
                continue;
            }
        };
        let live_sha = if target.exists() {
            hash_file_stream(&target, MAX_CAS_BLOB_BYTES).ok().flatten()
        } else {
            None
        };
        if live_sha != rec.post_rewind_sha256 {
            skipped.push(RewindSkippedFile {
                path: rec.path.clone(),
                reason: "modified after rewind".into(),
            });
            continue;
        }
        match rec.action {
            RewindFileAction::Recreate => {
                if target.exists() {
                    if let Err(err) = std::fs::remove_file(&target) {
                        skipped.push(RewindSkippedFile {
                            path: rec.path.clone(),
                            reason: format!("undo remove failed: {err}"),
                        });
                        continue;
                    }
                }
                restored.push(rec.path.clone());
            }
            RewindFileAction::Restore | RewindFileAction::Delete => {
                let Some(ref backup_rel) = rec.backup_rel else {
                    continue;
                };
                let bytes = match std::fs::read(undo_dir.join(backup_rel)) {
                    Ok(b) => b,
                    Err(err) => {
                        skipped.push(RewindSkippedFile {
                            path: rec.path.clone(),
                            reason: format!("missing undo backup: {err}"),
                        });
                        continue;
                    }
                };
                if let Err(err) = write_bytes_atomic(&target, &bytes) {
                    skipped.push(RewindSkippedFile {
                        path: rec.path.clone(),
                        reason: format!("undo write failed: {err}"),
                    });
                    continue;
                }
                restored.push(rec.path.clone());
            }
        }
    }
    (restored, skipped)
}
