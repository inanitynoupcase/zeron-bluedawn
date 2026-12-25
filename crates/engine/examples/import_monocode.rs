use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, REGISTRY_DOC_ID, RegistryDoc, SessionDoc,
    SessionMessageEntry, cap_utf8_bytes,
};
use zeron_proto::{AccessMode, Chat, ChatConfig, HarnessId, SandboxLevel, Space};
use zeron_sync::DocsStore;

const MAX_TURNS_PER_CHAT: usize = 200;
const MAX_PART_BYTES: usize = 32 * 1024;
const PREVIEW_MAX_BYTES: usize = 140;

#[derive(Debug, Default)]
struct Args {
    source: Option<PathBuf>,
    dry_run: bool,
    include_empty: bool,
    force: bool,
    limit: Option<usize>,
    id: Option<String>,
}

#[derive(Debug)]
struct MonoRow {
    id: String,
    cwd: String,
    harness: String,
    title: String,
    provider_session_id: String,
    blocks_json: String,
    branch: String,
    worktree_cwd: String,
    archived: bool,
    created_at_ms: i64,
    updated_at_ms: i64,
    has_user_message: bool,
}

#[derive(Debug)]
struct ParsedTurn {
    role: MessageRole,
    text: String,
    ts_ms: i64,
}

fn parse_args() -> Result<Args> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--source" => {
                let val = it.next().context("--source requires a path")?;
                args.source = Some(PathBuf::from(val));
            }
            "--dry-run" => args.dry_run = true,
            "--include-empty" => args.include_empty = true,
            "--force" => args.force = true,
            "--limit" => {
                let val = it.next().context("--limit requires a number")?;
                args.limit = Some(val.parse().context("invalid --limit value")?);
            }
            "--id" => {
                let val = it.next().context("--id requires a session id or prefix")?;
                args.id = Some(val);
            }
            "-h" | "--help" => {
                println!(
                    "Usage: import_monocode [--source <monocode.db>] [--dry-run] [--include-empty] [--force] [--limit N] [--id PREFIX]"
                );
                std::process::exit(0);
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(args)
}

fn default_monocode_db() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .context("could not resolve APPDATA for default MonoCode DB path")?;
    Ok(appdata.join("com.monocode.desktop").join("monocode.db"))
}

fn zeron_data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("ZERON_DATA_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .context("could not resolve LOCALAPPDATA")?;
    Ok(local.join("Zeron"))
}

fn resolve_target_store(data_dir: &Path) -> Result<PathBuf> {
    let session_path = data_dir.join("session.json");
    if let Ok(raw) = std::fs::read_to_string(&session_path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
    {
        let org = val
            .get("orgId")
            .or_else(|| val.get("org_id"))
            .or_else(|| val.get("workspaceId"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let user = val
            .get("userId")
            .or_else(|| val.get("user_id"))
            .or_else(|| val.get("user").and_then(|u| u.get("id")))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if let (Some(org), Some(user)) = (org, user) {
            let candidate = data_dir.join("orgs").join(org).join(user);
            if candidate.join("docs.sqlite3").is_file() {
                return Ok(candidate);
            }
        }
    }

    let orgs_dir = data_dir.join("orgs");
    if orgs_dir.is_dir() {
        let mut found = Vec::new();
        for org_entry in std::fs::read_dir(&orgs_dir)?.flatten() {
            let org_path = org_entry.path();
            if !org_path.is_dir() {
                continue;
            }
            for user_entry in std::fs::read_dir(&org_path)?.flatten() {
                let user_path = user_entry.path();
                if user_path.join("docs.sqlite3").is_file() {
                    found.push(user_path);
                }
            }
        }
        if found.len() == 1 {
            return Ok(found.remove(0));
        }
    }

    Ok(data_dir.join("profiles").join("local"))
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut s = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn parse_timestamp_ms(raw: &str, fallback_ms: i64) -> i64 {
    let s = raw.trim();
    if s.is_empty() {
        return fallback_ms;
    }
    if let Ok(num) = s.parse::<i64>() {
        return normalize_epoch_ms(num);
    }
    if let Ok(num) = s.parse::<f64>() {
        if num.is_finite() {
            return normalize_epoch_ms(num as i64);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return dt.timestamp_millis();
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Utc.from_utc_datetime(&naive).timestamp_millis();
        }
    }
    fallback_ms
}

fn normalize_epoch_ms(val: i64) -> i64 {
    if val.abs() < 10_000_000_000 {
        val.saturating_mul(1000)
    } else {
        val
    }
}

fn sql_value_to_ms(val: SqlValue, fallback_ms: i64) -> i64 {
    match val {
        SqlValue::Integer(n) => {
            if n <= 0 {
                fallback_ms
            } else {
                normalize_epoch_ms(n)
            }
        }
        SqlValue::Real(f) => {
            if !f.is_finite() || f <= 0.0 {
                fallback_ms
            } else {
                normalize_epoch_ms(f as i64)
            }
        }
        SqlValue::Text(s) => parse_timestamp_ms(&s, fallback_ms),
        _ => fallback_ms,
    }
}

fn sql_value_to_bool(val: SqlValue) -> bool {
    match val {
        SqlValue::Integer(n) => n != 0,
        SqlValue::Real(f) => f != 0.0,
        SqlValue::Text(s) => {
            let t = s.trim().to_ascii_lowercase();
            matches!(t.as_str(), "1" | "true" | "yes")
        }
        _ => false,
    }
}

fn json_ts_ms(v: &Value, keys: &[&str], fallback_ms: i64) -> i64 {
    for key in keys {
        if let Some(field) = v.get(*key) {
            if let Some(n) = field.as_i64() {
                if n > 0 {
                    return normalize_epoch_ms(n);
                }
            } else if let Some(f) = field.as_f64() {
                if f.is_finite() && f > 0.0 {
                    return normalize_epoch_ms(f as i64);
                }
            } else if let Some(s) = field.as_str() {
                let parsed = parse_timestamp_ms(s, fallback_ms);
                if parsed != fallback_ms || !s.trim().is_empty() {
                    return parsed;
                }
            }
        }
    }
    fallback_ms
}

fn strip_extended_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    }
}

fn normalize_windows_drive(path: &str) -> String {
    let mut normalized = path.replace('/', "\\");
    let mut chars = normalized.chars();
    if let (Some(drive), Some(':')) = (chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
    {
        normalized = format!("{}:{}", drive.to_ascii_uppercase(), &normalized[2..]);
    }
    let trimmed = normalized.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    }
}

fn normalize_cwd(raw: &str) -> Option<(String, bool)> {
    let cleaned = strip_extended_prefix(raw);
    let cleaned = cleaned.trim().trim_end_matches(['\\', '/']);
    if cleaned.is_empty() {
        return None;
    }

    if let Some(rest) = cleaned.strip_prefix("/Users/PC/") {
        if let Ok(mirror_root) = std::env::var("MONOCODE_MAC_MIRROR_ROOT")
            && !mirror_root.trim().is_empty()
        {
            let mapped = normalize_windows_drive(&format!(
                r"{}\{}",
                mirror_root.trim_end_matches(['\\', '/']),
                rest.replace('/', "\\")
            ));
            if Path::new(&mapped).is_dir() {
                return Some((mapped, true));
            }
        }
        return Some((cleaned.to_string(), false));
    }

    let bytes = cleaned.as_bytes();
    let is_win = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if is_win {
        let norm = normalize_windows_drive(cleaned);
        let exists = Path::new(&norm).is_dir();
        return Some((norm, exists));
    }

    // Non-Windows POSIX paths (like /Users) resolve against the current drive root on Windows.
    Some((cleaned.to_string(), false))
}

fn is_scratch_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    lower.contains("scratch-workspaces") || lower.contains(r"\appdata\local\temp")
}

fn resolve_session_paths(row: &MonoRow) -> (Option<String>, String) {
    let candidate = if !row.worktree_cwd.trim().is_empty() {
        match normalize_cwd(&row.worktree_cwd) {
            Some((p, true)) => Some((p, true)),
            _ => normalize_cwd(&row.cwd),
        }
    } else {
        normalize_cwd(&row.cwd)
    };

    match candidate {
        Some((norm, true)) if !is_scratch_path(&norm) => (Some(norm.clone()), norm),
        Some((norm, true)) => (None, norm),
        _ => (None, "~".to_string()),
    }
}

fn map_harness(raw: &str) -> (HarnessId, &'static str) {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claude_code" => (HarnessId::ClaudeCode, "claude-code"),
        "codex" => (HarnessId::Codex, "codex"),
        "antigravity" => (HarnessId::Antigravity, "antigravity"),
        "opencode" => (HarnessId::Opencode, "opencode"),
        "cursor" => (HarnessId::Cursor, "cursor"),
        _ => (HarnessId::ClaudeCode, "claude-code"),
    }
}

fn parse_blocks(blocks_json: &str, fallback_ms: i64) -> (Vec<ParsedTurn>, usize) {
    let trimmed = blocks_json.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return (Vec::new(), 0);
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) else {
        return (Vec::new(), 0);
    };
    let mut turns = Vec::new();
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let role_str = obj
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let (role, ts_keys): (MessageRole, &[&str]) = match role_str.as_str() {
            "user" => (MessageRole::User, &["startedAt", "sentAt", "createdAt"]),
            "assistant" => (MessageRole::Assistant, &["sentAt", "startedAt", "createdAt"]),
            _ => continue,
        };
        let text = obj
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if text.is_empty() {
            continue;
        }
        let ts_ms = json_ts_ms(&item, ts_keys, fallback_ms);
        turns.push(ParsedTurn {
            role,
            text: cap_utf8_bytes(text, MAX_PART_BYTES),
            ts_ms,
        });
    }

    let total_visible = turns.len();
    if turns.len() > MAX_TURNS_PER_CHAT {
        let drop_n = turns.len() - MAX_TURNS_PER_CHAT;
        turns.drain(0..drop_n);
    }
    (turns, total_visible)
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn ms_to_utc(ms: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Utc::now)
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let source_db = match args.source {
        Some(p) => p,
        None => default_monocode_db()?,
    };
    let data_dir = zeron_data_dir()?;
    let device_id = std::fs::read_to_string(data_dir.join("device-id"))
        .context("failed to read Zeron device-id")?
        .trim()
        .to_string();
    let target_root = resolve_target_store(&data_dir)?;

    println!("device_id:    {device_id}");
    println!("target_store: {}", target_root.join("docs.sqlite3").display());
    println!("source_db:    {}", source_db.display());
    println!(
        "mode:         {}",
        if args.dry_run { "DRY RUN" } else { "LIVE IMPORT" }
    );

    if !source_db.is_file() {
        bail!("missing MonoCode DB at {}", source_db.display());
    }

    let conn = Connection::open_with_flags(
        &source_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(3000));

    let now_ms = Utc::now().timestamp_millis();
    let sql = "
        SELECT id, cwd, harness, model, title, provider_session_id, blocks_json,
               branch, worktree_cwd, archived, created_at, updated_at, has_user_message
        FROM sessions
        ORDER BY updated_at DESC
    ";
    let mut stmt = conn.prepare(sql)?;
    let mut rows: Vec<MonoRow> = stmt
        .query_map([], |r| {
            let updated_at_ms = sql_value_to_ms(r.get::<_, SqlValue>(11)?, now_ms);
            let created_at_ms = sql_value_to_ms(r.get::<_, SqlValue>(10)?, updated_at_ms);
            Ok(MonoRow {
                id: r.get::<_, String>(0)?,
                cwd: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                harness: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                title: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                provider_session_id: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                blocks_json: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                branch: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                worktree_cwd: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                archived: sql_value_to_bool(r.get::<_, SqlValue>(9)?),
                created_at_ms,
                updated_at_ms,
                has_user_message: sql_value_to_bool(r.get::<_, SqlValue>(12)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    drop(conn);

    if let Some(ref prefix) = args.id {
        rows.retain(|r| r.id == *prefix || r.id.starts_with(prefix));
    }
    if let Some(lim) = args.limit {
        rows.truncate(lim);
    }

    println!("total rows scanned: {}", rows.len());

    let mut prepared: Vec<(&MonoRow, Option<String>, String, Vec<ParsedTurn>, usize)> = Vec::new();
    let mut empty_skipped = 0usize;
    let mut unique_workspaces: BTreeMap<String, String> = BTreeMap::new();

    for row in &rows {
        let fallback_ms = if row.updated_at_ms > 0 {
            row.updated_at_ms
        } else {
            row.created_at_ms
        };
        let (turns, total_vis) = parse_blocks(&row.blocks_json, fallback_ms);
        if !args.include_empty && !row.has_user_message && turns.is_empty() {
            empty_skipped += 1;
            continue;
        }
        let (space_path, cwd_str) = resolve_session_paths(row);
        if let Some(ref ws) = space_path {
            unique_workspaces
                .entry(ws.to_ascii_lowercase())
                .or_insert_with(|| ws.clone());
        }
        prepared.push((row, space_path, cwd_str, turns, total_vis));
    }

    if args.dry_run {
        println!("\n=== Workspaces ({}) ===", unique_workspaces.len());
        for ws in unique_workspaces.values() {
            let is_git = Path::new(ws).join(".git").exists();
            println!("  {ws} (git={is_git})");
        }
        let mut total_kept_turns = 0usize;
        let mut archived_count = 0usize;
        let mut zero_turn_kept = 0usize;
        let mut with_psid = 0usize;
        let mut harness_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        for (row, space_path, _cwd_str, turns, total_vis) in &prepared {
            total_kept_turns += turns.len();
            if row.archived {
                archived_count += 1;
            }
            if turns.is_empty() {
                zero_turn_kept += 1;
            }
            if !row.provider_session_id.trim().is_empty() {
                with_psid += 1;
            }
            let (_, slug) = map_harness(&row.harness);
            *harness_counts.entry(slug).or_insert(0) += 1;
            if *total_vis == 0 {
                println!(
                    "  [0-turn] {} | harness={} | archived={} | psid={} | ws={} | {}",
                    &row.id[..8.min(row.id.len())],
                    slug,
                    row.archived,
                    if row.provider_session_id.trim().is_empty() {
                        "no"
                    } else {
                        "yes"
                    },
                    space_path.as_deref().unwrap_or("~"),
                    row.title.trim()
                );
            }
        }
        println!("\n=== Harnesses ===");
        for (slug, cnt) in &harness_counts {
            println!("  {slug}: {cnt}");
        }
        println!(
            "\nDRY RUN summary: workspaces={} chats_to_import={} archived={} empty_skipped={} \
             zero_turn_kept={} with_provider_session_id={} total_kept_turns={}",
            unique_workspaces.len(),
            prepared.len(),
            archived_count,
            empty_skipped,
            zero_turn_kept,
            with_psid,
            total_kept_turns
        );
        return Ok(());
    }

    let store = DocsStore::open(&target_root)?;
    let mut registry = match store.load_row_deltas(REGISTRY_DOC_ID)? {
        Some((base, chain, tail)) => RegistryDoc::from_saved(&base, &chain, &tail, &device_id)?.0,
        None => RegistryDoc::new(&device_id),
    };

    let existing_spaces = registry.read_spaces()?;
    let mut ws_to_space_id: BTreeMap<String, String> = BTreeMap::new();
    let mut spaces_reused = 0usize;
    let mut spaces_created = 0usize;

    for (key_lower, ws_path) in &unique_workspaces {
        if let Some(sp) = existing_spaces.iter().find(|s| {
            s.device_id == device_id
                && s.path.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(ws_path)
        }) {
            ws_to_space_id.insert(key_lower.clone(), sp.id.clone());
            spaces_reused += 1;
            continue;
        }
        let hash = sha256_hex(&format!("{device_id}:{key_lower}"));
        let space_id = format!("mc-sp-{}", &hash[..12]);
        let name = Path::new(ws_path)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let space = Space {
            id: space_id.clone(),
            device_id: device_id.clone(),
            path: ws_path.clone(),
            name,
            git_detected: Path::new(ws_path).join(".git").exists(),
            git_checked_at: None,
            checkout_id: None,
            repository_id: None,
            github_repo: None,
            icon: None,
            created_at: Utc::now(),
        };
        registry.upsert_space(&space)?;
        ws_to_space_id.insert(key_lower.clone(), space_id);
        spaces_created += 1;
    }

    let existing_chat_ids: HashSet<String> = registry
        .read_chats()?
        .into_iter()
        .map(|c| c.id)
        .collect();

    let mut chats_imported = 0usize;
    let mut chats_skipped = 0usize;
    let mut archived_imported = 0usize;
    let mut total_turns_written = 0usize;

    for (row, space_path, cwd_str, turns, total_vis) in &prepared {
        let chat_id = format!("mc-{}", row.id);
        if existing_chat_ids.contains(&chat_id) && !args.force {
            chats_skipped += 1;
            continue;
        }

        let (harness, harness_slug) = map_harness(&row.harness);
        let doc = SessionDoc::init(&chat_id)?;
        let first_ts_ms = turns
            .first()
            .map(|t| t.ts_ms)
            .unwrap_or(row.created_at_ms);
        let last_ts_ms = turns
            .last()
            .map(|t| t.ts_ms)
            .unwrap_or(row.updated_at_ms.max(first_ts_ms));

        if *total_vis > turns.len() {
            let note_id = format!("mc-{}-trunc", row.id);
            doc.push_message(&SessionMessageEntry {
                id: note_id.clone(),
                role: MessageRole::System,
                parts: vec![MessagePart::Text {
                    id: format!("{note_id}-t"),
                    text: format!(
                        "[Imported from MonoCode: showing last {} of {} visible turns; full session history linked for resume]",
                        turns.len(),
                        total_vis
                    ),
                }],
                created_at: first_ts_ms.saturating_sub(1),
                device_id: device_id.clone(),
                status: Some(MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
            })?;
        }

        let mut last_preview = String::new();
        for (idx, turn) in turns.iter().enumerate() {
            let msg_id = format!("mc-{}-t{idx}", row.id);
            doc.push_message(&SessionMessageEntry {
                id: msg_id.clone(),
                role: turn.role,
                parts: vec![MessagePart::Text {
                    id: format!("{msg_id}-t"),
                    text: turn.text.clone(),
                }],
                created_at: turn.ts_ms,
                device_id: device_id.clone(),
                status: Some(MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
            })?;
            total_turns_written += 1;
            last_preview = turn.text.clone();
        }

        let snapshot = doc.export_snapshot()?;
        store.save_snapshot(&chat_id, &snapshot)?;

        let space_id = space_path
            .as_ref()
            .and_then(|ws| ws_to_space_id.get(&ws.to_ascii_lowercase()).cloned());

        let clean_title = non_empty(&row.title)
            .unwrap_or_else(|| format!("MonoCode {}", &row.id[..8.min(row.id.len())]));
        let preview_single_line = last_preview
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let preview_opt = if preview_single_line.is_empty() {
            None
        } else {
            Some(cap_utf8_bytes(&preview_single_line, PREVIEW_MAX_BYTES))
        };

        let chat = Chat {
            id: chat_id,
            device_id: device_id.clone(),
            title: Some(clean_title),
            archived: row.archived,
            cwd: Some(cwd_str.clone()),
            branch: non_empty(&row.branch),
            checkout_id: None,
            source_context: None,
            config: Some(ChatConfig {
                harness,
                model: None,
                reasoning: None,
                unrecognized_reasoning: None,
                model_options: Default::default(),
                sandbox: SandboxLevel::DangerFullAccess,
                unrecognized_sandbox: None,
                access: AccessMode::FullAccess,
                plan: false,
            }),
            last_message_preview: preview_opt,
            last_message_at: Some(ms_to_utc(last_ts_ms)),
            created_at: ms_to_utc(first_ts_ms),
            harness_session_id: non_empty(&row.provider_session_id),
            harness_session_cwd: Some(cwd_str.clone()),
            harness_session_harness: Some(harness_slug.to_string()),
            space_id,
            last_seen_at: Some(ms_to_utc(last_ts_ms)),
            room_gen: None,
            parent_chat_id: None,
            child_kind: None,
            sleep: None,
        };
        registry.upsert_chat(&chat)?;
        chats_imported += 1;
        if row.archived {
            archived_imported += 1;
        }
    }

    let reg_bytes = registry.to_bytes()?;
    store.save_snapshot_base(REGISTRY_DOC_ID, &reg_bytes)?;

    println!(
        "\nIMPORT DONE: spaces_created={spaces_created} spaces_reused={spaces_reused} \
         chats_imported={chats_imported} chats_skipped={chats_skipped} \
         empty_skipped={empty_skipped} archived_imported={archived_imported} \
         turns_written={total_turns_written}"
    );
    Ok(())
}
