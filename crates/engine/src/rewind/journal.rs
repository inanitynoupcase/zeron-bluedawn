use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zeron_doc::SessionMessageEntry;

use super::gate::{ProviderGate, write_json_atomic};
use super::restore::UndoFileRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Phase {
    Prepared,
    GateWritten,
    FilesApplied,
    Committed,
    Undone,
    Aborted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RewindJournal {
    pub op_id: String,
    pub chat_id: String,
    pub root: String,
    pub phase: Phase,
    pub target_entry_id: String,
    pub marker_entry_id: String,
    pub rewind_epoch: u64,
    pub cut_entries: Vec<SessionMessageEntry>,
    pub doc_snapshot_b64: String,
    pub prev_sessions: Vec<String>,
    #[serde(default)]
    pub file_records: Vec<UndoFileRecord>,
    pub created_at_ms: i64,
}

fn ops_path(chat_dir: &Path, op_id: &str) -> PathBuf {
    chat_dir.join("ops").join(format!("{op_id}.json"))
}

impl RewindJournal {
    pub(crate) fn save(&self, chat_dir: &Path) -> std::io::Result<()> {
        write_json_atomic(&ops_path(chat_dir, &self.op_id), self)
    }

    pub(crate) fn load(chat_dir: &Path, op_id: &str) -> Option<Self> {
        let raw = std::fs::read_to_string(ops_path(chat_dir, op_id)).ok()?;
        serde_json::from_str(&raw).ok()
    }
}

pub(crate) fn recover_on_boot(data_dir: &Path) -> usize {
    let root = data_dir.join("rewind");
    let Ok(chat_dirs) = std::fs::read_dir(&root) else {
        return 0;
    };
    let mut recovered = 0usize;
    for chat_entry in chat_dirs.flatten() {
        let chat_dir = chat_entry.path();
        let ops_dir = chat_dir.join("ops");
        let Ok(ops) = std::fs::read_dir(&ops_dir) else {
            continue;
        };
        for op_entry in ops.flatten() {
            let path = op_entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut journal) = serde_json::from_str::<RewindJournal>(&raw) else {
                continue;
            };
            match journal.phase {
                Phase::Prepared => {
                    journal.phase = Phase::Aborted;
                    let _ = journal.save(&chat_dir);
                    recovered += 1;
                }
                Phase::GateWritten | Phase::FilesApplied => {
                    let mut gate = ProviderGate::load(&chat_dir);
                    let mut changed = false;
                    for id in &journal.prev_sessions {
                        if !id.is_empty() && gate.forbidden_sessions.insert(id.clone()) {
                            changed = true;
                        }
                    }
                    if !gate.owes_replay {
                        gate.owes_replay = true;
                        changed = true;
                    }
                    if changed {
                        let _ = gate.save_atomic(&chat_dir);
                    }
                    tracing::warn!(
                        chat = %journal.chat_id,
                        op = %journal.op_id,
                        phase = ?journal.phase,
                        "aborted interrupted rewind op on boot; old provider sessions kept forbidden"
                    );
                    journal.phase = Phase::Aborted;
                    let _ = journal.save(&chat_dir);
                    recovered += 1;
                }
                Phase::Committed | Phase::Undone | Phase::Aborted => {}
            }
        }
    }
    recovered
}
