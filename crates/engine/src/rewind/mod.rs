pub(crate) mod gate;
pub(crate) mod journal;
pub(crate) mod manifest;
pub(crate) mod restore;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zeron_proto::{
    GetRewindStateResponse, RewindCoverage,
};

use self::gate::ProviderGate;
use self::manifest::{
    Manifest, PlannedFile, SCAN_DEADLINE, TurnRecord, compute_file_candidates, load_turns,
    save_turns, scan_manifest,
};

const PREVIEW_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub(crate) struct CachedPreview {
    pub chat_id: String,
    pub target_entry_id: String,
    pub target_turn_entry_id: String,
    pub expected_head_entry_id: String,
    pub rewind_epoch: u64,
    pub root: PathBuf,
    pub files: Vec<PlannedFile>,
    pub coverage: RewindCoverage,
    pub created_at: Instant,
}

#[derive(Debug, Clone)]
pub(crate) struct PendingReplay {
    pub workspace_note: Option<String>,
}

struct RewindStoreInner {
    data_dir: PathBuf,
    active_roots: Mutex<HashMap<PathBuf, HashSet<String>>>,
    previews: Mutex<HashMap<String, CachedPreview>>,
    active_turns: Mutex<HashMap<String, (String, PathBuf)>>,
}

#[derive(Clone)]
pub struct RewindStore {
    inner: Arc<RewindStoreInner>,
}

fn sanitize_chat_id(chat_id: &str) -> String {
    chat_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl RewindStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(RewindStoreInner {
                data_dir,
                active_roots: Mutex::new(HashMap::new()),
                previews: Mutex::new(HashMap::new()),
                active_turns: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) fn chat_dir(&self, chat_id: &str) -> PathBuf {
        self.inner
            .data_dir
            .join("rewind")
            .join(sanitize_chat_id(chat_id))
    }

    pub fn recover_on_boot(&self) -> usize {
        journal::recover_on_boot(&self.inner.data_dir)
    }

    pub(crate) fn load_gate(&self, chat_id: &str) -> ProviderGate {
        ProviderGate::load(&self.chat_dir(chat_id))
    }

    pub(crate) fn save_gate(&self, chat_id: &str, gate: &ProviderGate) -> std::io::Result<()> {
        gate.save_atomic(&self.chat_dir(chat_id))
    }

    pub(crate) fn is_session_forbidden(&self, chat_id: &str, session_id: &str) -> bool {
        self.load_gate(chat_id).is_forbidden(session_id)
    }

    pub(crate) fn pending_replay(&self, chat_id: &str) -> Option<PendingReplay> {
        let gate = self.load_gate(chat_id);
        gate.owes_replay.then_some(PendingReplay {
            workspace_note: gate.workspace_note,
        })
    }

    pub(crate) fn mark_replay_delivered(&self, chat_id: &str) {
        let dir = self.chat_dir(chat_id);
        let mut gate = ProviderGate::load(&dir);
        if gate.mark_replay_delivered() {
            let _ = gate.save_atomic(&dir);
        }
    }

    pub(crate) fn invalidate_undo_on_send(&self, chat_id: &str) {
        let dir = self.chat_dir(chat_id);
        let mut gate = ProviderGate::load(&dir);
        if gate.invalidate_undo_on_send() {
            let _ = gate.save_atomic(&dir);
        }
    }

    pub(crate) fn is_command_superseded(
        &self,
        chat_id: &str,
        based_on_turn_id: Option<&str>,
        issued_at_ms: i64,
    ) -> bool {
        self.load_gate(chat_id)
            .is_command_superseded(based_on_turn_id, issued_at_ms)
    }

    pub(crate) fn state(&self, chat_id: &str, tail_entry_id: Option<&str>) -> GetRewindStateResponse {
        let gate = self.load_gate(chat_id);
        let can_undo = gate.active_undo_op_id.is_some()
            && gate.active_undo_marker_id.as_deref().is_some()
            && tail_entry_id == gate.active_undo_marker_id.as_deref();
        GetRewindStateResponse {
            chat_id: chat_id.to_owned(),
            rewind_epoch: gate.rewind_epoch,
            undo_op_id: gate.active_undo_op_id,
            undo_marker_id: gate.active_undo_marker_id,
            undo_removed_count: gate.active_undo_removed_count,
            can_undo,
            owes_replay: gate.owes_replay,
        }
    }

    pub(crate) fn store_preview(&self, preview: CachedPreview) -> String {
        let token = uuid::Uuid::new_v4().to_string();
        let mut map = lock(&self.inner.previews);
        map.retain(|_, p| p.created_at.elapsed() < PREVIEW_TTL);
        map.insert(token.clone(), preview);
        token
    }

    pub(crate) fn take_preview(&self, token: &str) -> Option<CachedPreview> {
        let mut map = lock(&self.inner.previews);
        map.retain(|_, p| p.created_at.elapsed() < PREVIEW_TTL);
        map.remove(token)
    }

    pub(crate) fn capture_pre_turn(&self, chat_id: &str, user_entry_id: &str, root: &Path) {
        if root.as_os_str().is_empty() || !root.is_dir() {
            return;
        }
        let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let overlapping: Vec<String> = {
            let mut active = lock(&self.inner.active_roots);
            let set = active.entry(canonical.clone()).or_default();
            let others: Vec<String> = set.iter().filter(|id| id.as_str() != chat_id).cloned().collect();
            set.insert(chat_id.to_owned());
            others
        };
        lock(&self.inner.active_turns).insert(
            chat_id.to_owned(),
            (user_entry_id.to_owned(), canonical.clone()),
        );

        let dir = self.chat_dir(chat_id);
        let mut turns = load_turns(&dir);
        let prev_manifest: Option<&Manifest> = turns
            .last()
            .and_then(|t| t.post.as_ref().or(Some(&t.pre)));
        let pre = scan_manifest(&dir, &canonical, prev_manifest, SCAN_DEADLINE, now_ms());
        let coverage = pre.coverage;
        // Also flag previous overlapping turn on the same root if still active.
        if !overlapping.is_empty() {
            for other in &overlapping {
                let odir = self.chat_dir(other);
                let mut oturns = load_turns(&odir);
                if let Some(last) = oturns.last_mut()
                    && last.post.is_none()
                    && !last.overlapping_chats.contains(&chat_id.to_owned())
                {
                    last.overlapping_chats.push(chat_id.to_owned());
                    let _ = save_turns(&odir, &mut oturns);
                }
            }
        }
        turns.push(TurnRecord {
            user_entry_id: user_entry_id.to_owned(),
            root: canonical.to_string_lossy().into_owned(),
            started_at_ms: now_ms(),
            ended_at_ms: None,
            pre,
            post: None,
            coverage,
            overlapping_chats: overlapping,
        });
        let _ = save_turns(&dir, &mut turns);
    }

    pub(crate) fn capture_post_turn(&self, chat_id: &str) {
        let Some((user_entry_id, canonical)) = lock(&self.inner.active_turns).remove(chat_id) else {
            return;
        };
        {
            let mut active = lock(&self.inner.active_roots);
            if let Some(set) = active.get_mut(&canonical) {
                set.remove(chat_id);
                if set.is_empty() {
                    active.remove(&canonical);
                }
            }
        }
        let dir = self.chat_dir(chat_id);
        let mut turns = load_turns(&dir);
        if let Some(turn) = turns
            .iter_mut()
            .rev()
            .find(|t| t.user_entry_id == user_entry_id && t.post.is_none())
        {
            let post = scan_manifest(&dir, &canonical, Some(&turn.pre), SCAN_DEADLINE, now_ms());
            turn.coverage = match (turn.coverage, post.coverage) {
                (manifest::RewindCoverageWire::None, _)
                | (_, manifest::RewindCoverageWire::None) => manifest::RewindCoverageWire::None,
                (manifest::RewindCoverageWire::Partial, _)
                | (_, manifest::RewindCoverageWire::Partial) => {
                    manifest::RewindCoverageWire::Partial
                }
                _ => manifest::RewindCoverageWire::Full,
            };
            turn.post = Some(post);
            turn.ended_at_ms = Some(now_ms());
            let _ = save_turns(&dir, &mut turns);
        }
    }

    pub(crate) fn plan_rewind(
        &self,
        chat_id: &str,
        cut_entry_ids: &[String],
        fallback_root: Option<&Path>,
    ) -> (PathBuf, Vec<PlannedFile>, RewindCoverage, bool) {
        let dir = self.chat_dir(chat_id);
        let turns = load_turns(&dir);
        let cut_idx = turns
            .iter()
            .position(|t| cut_entry_ids.iter().any(|id| id == &t.user_entry_id));
        let Some(idx) = cut_idx else {
            let root = fallback_root.map(Path::to_path_buf).unwrap_or_default();
            return (root, Vec::new(), RewindCoverage::None, false);
        };
        let root = PathBuf::from(&turns[idx].root);
        let (files, coverage, overlap) = compute_file_candidates(&dir, &turns, idx, &root);
        (root, files, coverage, overlap)
    }

    pub(crate) fn truncate_turns_after_rewind(&self, chat_id: &str, cut_entry_ids: &[String]) {
        let dir = self.chat_dir(chat_id);
        let mut turns = load_turns(&dir);
        let before = turns.len();
        turns.retain(|t| !cut_entry_ids.iter().any(|id| id == &t.user_entry_id));
        if turns.len() != before {
            let _ = save_turns(&dir, &mut turns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeron_proto::{RewindFileAction, RewindFileStatus};

    #[test]
    fn non_git_nested_repos_restore_byte_exact_and_never_touch_dot_git() {
        let data = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();
        let sub_repo = ws.path().join("sub_repo");
        std::fs::create_dir_all(sub_repo.join(".git")).unwrap();
        let head_path = sub_repo.join(".git/HEAD");
        let index_path = sub_repo.join(".git/index");
        std::fs::write(&head_path, b"ref: refs/heads/main\n").unwrap();
        std::fs::write(&index_path, b"FAKEINDEX123").unwrap();
        let head_before = manifest::sha256_hex(&std::fs::read(&head_path).unwrap());
        let index_before = manifest::sha256_hex(&std::fs::read(&index_path).unwrap());

        let crlf_file = ws.path().join("notes.txt");
        let bin_file = ws.path().join("data.bin");
        let del_file = sub_repo.join("gone.txt");
        let crlf_orig = b"line1\r\nline2\r\n";
        let bin_orig = [0u8, 1, 2, 255, 128, 0, 42];
        std::fs::write(&crlf_file, crlf_orig).unwrap();
        std::fs::write(&bin_file, bin_orig).unwrap();
        std::fs::write(&del_file, b"keep me").unwrap();

        let store = RewindStore::new(data.path().to_path_buf());
        store.capture_pre_turn("chat-1", "u1", ws.path());

        // Turn 1: edit CRLF + binary, delete file, create new file
        let created = ws.path().join("added.txt");
        std::fs::write(&crlf_file, b"line1\nchanged\n").unwrap();
        std::fs::write(&bin_file, [9u8, 8, 7]).unwrap();
        std::fs::remove_file(&del_file).unwrap();
        std::fs::write(&created, b"new file").unwrap();
        store.capture_post_turn("chat-1");

        // Turn 2: edit CRLF again (multi-turn chain)
        store.capture_pre_turn("chat-1", "u2", ws.path());
        std::fs::write(&crlf_file, b"turn2\r\n").unwrap();
        store.capture_post_turn("chat-1");

        let (root, plans, coverage, overlap) =
            store.plan_rewind("chat-1", &["u1".into(), "u2".into()], Some(ws.path()));
        assert_eq!(coverage, RewindCoverage::Full);
        assert!(!overlap);
        assert_eq!(plans.len(), 4);
        assert!(plans.iter().all(|p| p.candidate.status == RewindFileStatus::Clean));
        assert!(plans.iter().all(|p| p.candidate.default_selected));
        assert!(plans.iter().any(|p| p.candidate.path == "added.txt" && p.candidate.action == RewindFileAction::Delete));
        assert!(plans.iter().any(|p| p.candidate.path == "sub_repo/gone.txt" && p.candidate.action == RewindFileAction::Recreate));

        // Restore all 4 files
        let dir = store.chat_dir("chat-1");
        let outcome = restore::apply_file_restores(&dir, "op-1", &root, &plans);
        assert_eq!(outcome.restored.len(), 4);
        assert!(outcome.skipped.is_empty());
        assert_eq!(std::fs::read(&crlf_file).unwrap(), crlf_orig);
        assert_eq!(std::fs::read(&bin_file).unwrap(), bin_orig);
        assert_eq!(std::fs::read(&del_file).unwrap(), b"keep me");
        assert!(!created.exists());

        // .git untouched
        assert_eq!(manifest::sha256_hex(&std::fs::read(&head_path).unwrap()), head_before);
        assert_eq!(manifest::sha256_hex(&std::fs::read(&index_path).unwrap()), index_before);

        // User edits notes.txt after rewind -> Undo skips notes.txt, restores the other 3
        std::fs::write(&crlf_file, b"user edit after rewind").unwrap();
        let (undone, skipped) =
            restore::apply_undo_files(&dir, "op-1", &root, &outcome.undo_records);
        assert_eq!(undone.len(), 3);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].path, "notes.txt");
        assert_eq!(std::fs::read(&crlf_file).unwrap(), b"user edit after rewind");
        assert_eq!(std::fs::read(&bin_file).unwrap(), [9u8, 8, 7]);
        assert!(!del_file.exists());
        assert_eq!(std::fs::read(&created).unwrap(), b"new file");
    }

    #[test]
    fn manual_edit_conflict_and_overlap_default_unchecked() {
        let data = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();
        let f = ws.path().join("a.txt");
        std::fs::write(&f, b"v0").unwrap();

        let store = RewindStore::new(data.path().to_path_buf());
        store.capture_pre_turn("chat-1", "u1", ws.path());
        std::fs::write(&f, b"v1").unwrap();
        store.capture_post_turn("chat-1");

        // User manually edits after post-turn -> Conflict, unchecked
        std::fs::write(&f, b"manual").unwrap();
        let (_, plans, _, _) = store.plan_rewind("chat-1", &["u1".into()], Some(ws.path()));
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].candidate.status, RewindFileStatus::Conflict);
        assert!(!plans[0].candidate.default_selected);

        // Concurrent overlap -> Overlap, unchecked
        store.capture_pre_turn("chat-a", "ua", ws.path());
        store.capture_pre_turn("chat-b", "ub", ws.path());
        std::fs::write(&f, b"both").unwrap();
        store.capture_post_turn("chat-a");
        store.capture_post_turn("chat-b");
        let (_, plans_a, _, overlap_a) =
            store.plan_rewind("chat-a", &["ua".into()], Some(ws.path()));
        assert!(overlap_a);
        assert_eq!(plans_a[0].candidate.status, RewindFileStatus::Overlap);
        assert!(!plans_a[0].candidate.default_selected);
    }

    #[test]
    fn journal_boot_recovery_aborts_and_keeps_session_forbidden() {
        let data = tempfile::tempdir().unwrap();
        let store = RewindStore::new(data.path().to_path_buf());
        let dir = store.chat_dir("chat-crash");
        let j = journal::RewindJournal {
            op_id: "op-crash".into(),
            chat_id: "chat-crash".into(),
            root: String::new(),
            phase: journal::Phase::GateWritten,
            target_entry_id: "u2".into(),
            marker_entry_id: "rewind-op-crash".into(),
            rewind_epoch: 1,
            cut_entries: Vec::new(),
            doc_snapshot_b64: String::new(),
            prev_sessions: vec!["old-sess-1".into()],
            file_records: Vec::new(),
            created_at_ms: 100,
        };
        j.save(&dir).unwrap();
        assert_eq!(store.recover_on_boot(), 1);
        let after = journal::RewindJournal::load(&dir, "op-crash").unwrap();
        assert_eq!(after.phase, journal::Phase::Aborted);
        assert!(store.is_session_forbidden("chat-crash", "old-sess-1"));
        assert!(store.pending_replay("chat-crash").is_some());
    }
}
