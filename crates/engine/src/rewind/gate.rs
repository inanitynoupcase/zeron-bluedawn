use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(crate) const GATE_FILE: &str = "gate.json";
const MAX_NOTE_PATHS: usize = 20;
const REMOTE_CLOCK_SKEW_GRACE_MS: i64 = 5_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderGate {
    #[serde(default)]
    pub rewind_epoch: u64,
    #[serde(default)]
    pub last_rewind_at_ms: i64,
    #[serde(default)]
    pub forbidden_sessions: BTreeSet<String>,
    #[serde(default)]
    pub owes_replay: bool,
    #[serde(default)]
    pub workspace_note: Option<String>,
    #[serde(default)]
    pub active_undo_op_id: Option<String>,
    #[serde(default)]
    pub active_undo_marker_id: Option<String>,
    #[serde(default)]
    pub active_undo_removed_count: u32,
    #[serde(default)]
    pub cut_entry_ids: BTreeSet<String>,
}

fn gate_path(chat_dir: &Path) -> PathBuf {
    chat_dir.join(GATE_FILE)
}

pub(crate) fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent")
    })?;
    std::fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    let tmp_path = tmp.into_temp_path();
    super::restore::atomic_replace_file(tmp_path.as_ref(), path)?;
    std::mem::forget(tmp_path);
    Ok(())
}

pub(crate) fn format_workspace_note(
    restored: &[String],
    kept: &[String],
    skipped: &[(String, String)],
    coverage: zeron_proto::RewindCoverage,
) -> String {
    let cov = match coverage {
        zeron_proto::RewindCoverage::Full => "full",
        zeron_proto::RewindCoverage::Partial => "partial",
        zeron_proto::RewindCoverage::None => "none",
    };
    let mut lines = vec![format!(
        "[Conversation rewound] Later turns were removed and are not part of this conversation. Files restored: {}. Kept: {}. Skipped: {}. Coverage: {}.",
        restored.len(),
        kept.len(),
        skipped.len(),
        cov
    )];
    let mut untouched: Vec<String> = Vec::new();
    for p in kept {
        untouched.push(p.clone());
    }
    for (p, reason) in skipped {
        untouched.push(format!("{p} ({reason})"));
    }
    if !untouched.is_empty() {
        lines.push("NOT restored, may still contain changes from removed turns:".to_owned());
        for item in untouched.iter().take(MAX_NOTE_PATHS) {
            lines.push(format!("- {item}"));
        }
        if untouched.len() > MAX_NOTE_PATHS {
            lines.push(format!("(+{} more)", untouched.len() - MAX_NOTE_PATHS));
        }
        lines.push("Disk is the source of truth: re-read before editing. Do not revert these files unless asked.".to_owned());
    } else if !restored.is_empty() {
        lines.push("Disk is the source of truth: re-read modified files before editing.".to_owned());
    }
    lines.join("\n")
}

impl ProviderGate {
    pub(crate) fn load(chat_dir: &Path) -> Self {
        let path = gate_path(chat_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_else(|err| {
            tracing::warn!(path = %path.display(), error = %err, "corrupt rewind gate.json; resetting");
            Self::default()
        })
    }

    pub(crate) fn save_atomic(&self, chat_dir: &Path) -> std::io::Result<()> {
        write_json_atomic(&gate_path(chat_dir), self)
    }

    pub(crate) fn is_forbidden(&self, session_id: &str) -> bool {
        !session_id.is_empty() && self.forbidden_sessions.contains(session_id)
    }

    pub(crate) fn record_rewind(
        &mut self,
        prev_sessions: impl IntoIterator<Item = String>,
        cut_entry_ids: impl IntoIterator<Item = String>,
        op_id: String,
        marker_id: String,
        removed_count: u32,
        workspace_note: String,
        now_ms: i64,
    ) {
        self.rewind_epoch = self.rewind_epoch.saturating_add(1);
        self.last_rewind_at_ms = now_ms;
        for id in prev_sessions {
            if !id.is_empty() {
                self.forbidden_sessions.insert(id);
            }
        }
        for id in cut_entry_ids {
            if !id.is_empty() {
                self.cut_entry_ids.insert(id);
            }
        }
        self.owes_replay = true;
        self.workspace_note = Some(workspace_note);
        self.active_undo_op_id = Some(op_id);
        self.active_undo_marker_id = Some(marker_id);
        self.active_undo_removed_count = removed_count;
    }

    pub(crate) fn record_undo(
        &mut self,
        restored_entry_ids: &[String],
        prev_sessions: impl IntoIterator<Item = String>,
        workspace_note: Option<String>,
        now_ms: i64,
    ) {
        self.rewind_epoch = self.rewind_epoch.saturating_add(1);
        self.last_rewind_at_ms = now_ms;
        for id in prev_sessions {
            if !id.is_empty() {
                self.forbidden_sessions.insert(id);
            }
        }
        for id in restored_entry_ids {
            self.cut_entry_ids.remove(id);
        }
        self.owes_replay = true;
        self.workspace_note = workspace_note;
        self.active_undo_op_id = None;
        self.active_undo_marker_id = None;
        self.active_undo_removed_count = 0;
    }

    pub(crate) fn mark_replay_delivered(&mut self) -> bool {
        if !self.owes_replay && self.workspace_note.is_none() {
            return false;
        }
        self.owes_replay = false;
        self.workspace_note = None;
        true
    }

    pub(crate) fn invalidate_undo_on_send(&mut self) -> bool {
        if self.active_undo_op_id.is_none()
            && self.active_undo_marker_id.is_none()
            && self.active_undo_removed_count == 0
        {
            return false;
        }
        self.active_undo_op_id = None;
        self.active_undo_marker_id = None;
        self.active_undo_removed_count = 0;
        true
    }

    pub(crate) fn is_command_superseded(
        &self,
        based_on_turn_id: Option<&str>,
        issued_at_ms: i64,
    ) -> bool {
        if self.rewind_epoch == 0 {
            return false;
        }
        if let Some(turn_id) = based_on_turn_id {
            if self.cut_entry_ids.contains(turn_id) {
                return true;
            }
            if self.active_undo_marker_id.as_deref() == Some(turn_id) {
                return false;
            }
            return issued_at_ms > 0
                && self.last_rewind_at_ms > 0
                && issued_at_ms < self.last_rewind_at_ms.saturating_sub(REMOTE_CLOCK_SKEW_GRACE_MS);
        }
        issued_at_ms > 0 && self.last_rewind_at_ms > 0 && issued_at_ms < self.last_rewind_at_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_round_trip_and_supersede_logic() {
        let dir = tempfile::tempdir().unwrap();
        let mut gate = ProviderGate::load(dir.path());
        assert_eq!(gate.rewind_epoch, 0);
        assert!(!gate.is_forbidden("s1"));

        gate.record_rewind(
            vec!["s1".into()],
            vec!["u2".into(), "a2".into()],
            "op1".into(),
            "rewind-op1".into(),
            2,
            format_workspace_note(
                &["a.rs".into()],
                &["b.rs".into()],
                &[("c.rs".into(), "locked".into())],
                zeron_proto::RewindCoverage::Full,
            ),
            10_000,
        );
        gate.save_atomic(dir.path()).unwrap();

        let reloaded = ProviderGate::load(dir.path());
        assert_eq!(reloaded.rewind_epoch, 1);
        assert!(reloaded.is_forbidden("s1"));
        assert!(reloaded.owes_replay);
        assert_eq!(reloaded.active_undo_op_id.as_deref(), Some("op1"));
        assert!(reloaded.is_command_superseded(Some("u2"), 12_000));
        assert!(reloaded.is_command_superseded(None, 9_999));
        assert!(!reloaded.is_command_superseded(Some("rewind-op1"), 5_000));
        assert!(!reloaded.is_command_superseded(Some("u1"), 12_000));
        assert!(!reloaded.is_command_superseded(Some("u1"), 5_500));
        assert!(reloaded.is_command_superseded(Some("u1"), 4_999));
    }

    #[test]
    fn replay_clear_and_undo_invalidation() {
        let mut gate = ProviderGate::default();
        gate.record_rewind(
            vec!["s1".into()],
            vec!["u2".into()],
            "op1".into(),
            "rewind-op1".into(),
            1,
            "note".into(),
            500,
        );
        assert!(gate.mark_replay_delivered());
        assert!(!gate.owes_replay);
        assert!(gate.workspace_note.is_none());
        assert_eq!(gate.active_undo_op_id.as_deref(), Some("op1"));
        assert!(gate.invalidate_undo_on_send());
        assert!(gate.active_undo_op_id.is_none());
        assert!(gate.is_forbidden("s1"));
    }
}
