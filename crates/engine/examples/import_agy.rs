use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader};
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
    dry_run: bool,
    limit: Option<usize>,
    id: Option<String>,
    no_db_copy: bool,
    force: bool,
}

#[derive(Debug)]
struct SummaryRow {
    conversation_id: String,
    title: String,
    preview: String,
    step_count: i64,
    last_modified_raw: String,
    workspace_uris: String,
}

#[derive(Debug)]
struct ParsedTurn {
    step_index: i64,
    role: MessageRole,
    text: String,
    ts_ms: i64,
}

fn parse_args() -> Result<Args> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dry-run" => args.dry_run = true,
            "--no-db-copy" => args.no_db_copy = true,
            "--force" => args.force = true,
            "--limit" => {
                let val = it.next().context("--limit requires a number")?;
                args.limit = Some(val.parse().context("invalid --limit value")?);
            }
            "--id" => {
                let val = it.next().context("--id requires a conversation UUID")?;
                args.id = Some(val);
            }
            "-h" | "--help" => {
                println!(
                    "Usage: import_agy [--dry-run] [--limit N] [--id UUID] [--no-db-copy] [--force]"
                );
                std::process::exit(0);
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(args)
}

fn user_home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .context("could not resolve USERPROFILE/HOME")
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

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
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

fn decode_workspace_dir(workspace_uris_json: &str) -> Option<String> {
    let trimmed = workspace_uris_json.trim();
    if trimmed.is_empty() {
        return None;
    }
    let arr: Vec<String> = serde_json::from_str(trimmed).ok()?;
    let first = arr.into_iter().find(|s| !s.trim().is_empty())?;
    let stripped = first
        .strip_prefix("file:///")
        .or_else(|| first.strip_prefix("file://"))
        .unwrap_or(&first);
    let mut decoded = percent_decode(stripped).replace('/', "\\");
    // Normalize Windows drive letter to uppercase (e.g. d:\hive -> D:\hive)
    let mut chars = decoded.chars();
    if let (Some(drive), Some(':')) = (chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
    {
        decoded = format!("{}:{}", drive.to_ascii_uppercase(), &decoded[2..]);
    }
    let trimmed_path = decoded.trim_end_matches(['\\', '/']).to_string();
    let p = Path::new(&trimmed_path);
    if p.is_dir() {
        Some(trimmed_path)
    } else {
        None
    }
}

fn parse_timestamp_ms(raw: &str, fallback_ms: i64) -> i64 {
    let s = raw.trim();
    if s.is_empty() {
        return fallback_ms;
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

fn strip_tag_block(input: &str, open: &str, close: &str) -> String {
    let mut out = input.to_string();
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(start) = lower.find(&open.to_ascii_lowercase()) else {
            break;
        };
        if let Some(end_rel) = lower[start..].find(&close.to_ascii_lowercase()) {
            let end = start + end_rel + close.len();
            out.replace_range(start..end, "");
        } else {
            break;
        }
    }
    out
}

fn extract_user_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let open = "<user_request>";
    let close = "</user_request>";
    if let Some(s) = lower.find(open) {
        let body_start = s + open.len();
        if let Some(e_rel) = lower[body_start..].find(close) {
            let inner = raw[body_start..body_start + e_rel].trim();
            if !inner.is_empty() {
                return inner.to_string();
            }
        }
    }
    let stripped = strip_tag_block(raw, "<CONTEXT_SUMMARY>", "</CONTEXT_SUMMARY>");
    let stripped = strip_tag_block(&stripped, "<ADDITIONAL_METADATA>", "</ADDITIONAL_METADATA>");
    let stripped = strip_tag_block(&stripped, "<SYSTEM_MESSAGE>", "</SYSTEM_MESSAGE>");
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_string()
    }
}

fn parse_transcript(path: &Path, fallback_ms: i64) -> (Vec<ParsedTurn>, usize) {
    let Ok(file) = std::fs::File::open(path) else {
        return (Vec::new(), 0);
    };
    let reader = BufReader::new(file);
    let mut turns = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let step_index = v
            .get("step_index")
            .and_then(Value::as_i64)
            .unwrap_or(turns.len() as i64);
        let entry_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        let source = v.get("source").and_then(Value::as_str).unwrap_or("");
        let created_raw = v.get("created_at").and_then(Value::as_str).unwrap_or("");
        let ts_ms = parse_timestamp_ms(created_raw, fallback_ms);

        match (entry_type, source) {
            ("USER_INPUT", "USER_EXPLICIT") => {
                let raw = v.get("content").and_then(Value::as_str).unwrap_or("");
                let text = extract_user_text(raw);
                if !text.is_empty() {
                    turns.push(ParsedTurn {
                        step_index,
                        role: MessageRole::User,
                        text: cap_utf8_bytes(&text, MAX_PART_BYTES),
                        ts_ms,
                    });
                }
            }
            ("PLANNER_RESPONSE", _) => {
                let raw = v.get("content").and_then(Value::as_str).unwrap_or("");
                let text = raw.trim();
                if !text.is_empty() {
                    turns.push(ParsedTurn {
                        step_index,
                        role: MessageRole::Assistant,
                        text: cap_utf8_bytes(text, MAX_PART_BYTES),
                        ts_ms,
                    });
                }
            }
            _ => {}
        }
    }

    let total_visible = turns.len();
    if turns.len() > MAX_TURNS_PER_CHAT {
        let drop_n = turns.len() - MAX_TURNS_PER_CHAT;
        turns.drain(0..drop_n);
    }
    (turns, total_visible)
}

fn copy_conversation_db(src: &Path, dst: &Path, force: bool) -> Result<bool> {
    if !src.is_file() {
        return Ok(false);
    }
    if dst.is_file() && !force {
        return Ok(false);
    }
    let parent = dst.parent().context("destination db has no parent")?;
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp",
        dst.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&tmp);

    let vacuum_res = (|| -> rusqlite::Result<()> {
        let conn = Connection::open_with_flags(
            src,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
        let tmp_str = tmp.to_string_lossy().replace('\\', "/");
        conn.execute("VACUUM INTO ?1", [tmp_str])?;
        Ok(())
    })();

    if let Err(err) = vacuum_res {
        let _ = std::fs::remove_file(&tmp);
        eprintln!(
            "  warn: VACUUM INTO failed for {} ({err}); falling back to file copy",
            src.display()
        );
        std::fs::copy(src, &tmp)?;
    }

    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    std::fs::rename(&tmp, dst)?;
    Ok(true)
}

fn ms_to_utc(ms: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Utc::now)
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let home = user_home()?;
    let data_dir = zeron_data_dir()?;
    let device_id = std::fs::read_to_string(data_dir.join("device-id"))
        .context("failed to read Zeron device-id")?
        .trim()
        .to_string();
    let target_root = resolve_target_store(&data_dir)?;

    let agy_root = home.join(".gemini").join("antigravity");
    let summaries_db = agy_root.join("conversation_summaries.db");
    let conv_src_dir = agy_root.join("conversations");
    let brain_dir = agy_root.join("brain");
    let acp_conv_dir = home.join(".gemini").join("antigravity-acp").join("conversations");

    println!("device_id:    {device_id}");
    println!("target_store: {}", target_root.join("docs.sqlite3").display());
    println!("source_db:    {}", summaries_db.display());
    println!(
        "mode:         {}",
        if args.dry_run { "DRY RUN" } else { "LIVE IMPORT" }
    );

    if !summaries_db.is_file() {
        bail!("missing Antigravity summaries DB at {}", summaries_db.display());
    }

    let conn = Connection::open_with_flags(
        &summaries_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));

    let sql = "
        SELECT s.conversation_id, s.title, s.preview, s.step_count, s.last_modified_time, s.workspace_uris
        FROM conversation_summaries s
        WHERE s.parent_conversation_id = '' AND s.nesting_depth = 0
          AND EXISTS (
            SELECT 1 FROM conversations_fts f
            WHERE f.conversation_id = s.conversation_id
              AND (f.archived = 0 OR f.archived = '0' OR f.archived = 'false')
          )
        ORDER BY s.last_modified_time DESC
    ";
    let mut stmt = conn.prepare(sql)?;
    let mut rows: Vec<SummaryRow> = stmt
        .query_map([], |r| {
            Ok(SummaryRow {
                conversation_id: r.get(0)?,
                title: r.get::<_, String>(1).unwrap_or_default(),
                preview: r.get::<_, String>(2).unwrap_or_default(),
                step_count: r.get::<_, i64>(3).unwrap_or(0),
                last_modified_raw: r.get::<_, String>(4).unwrap_or_default(),
                workspace_uris: r.get::<_, String>(5).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    drop(conn);

    if let Some(ref only_id) = args.id {
        rows.retain(|r| r.conversation_id == *only_id || r.conversation_id.starts_with(only_id));
    }
    if let Some(lim) = args.limit {
        rows.truncate(lim);
    }

    println!("matched conversations: {}", rows.len());

    // Pre-resolve workspaces
    let mut unique_workspaces: BTreeMap<String, String> = BTreeMap::new();
    for row in &rows {
        if let Some(ws) = decode_workspace_dir(&row.workspace_uris) {
            unique_workspaces
                .entry(ws.to_ascii_lowercase())
                .or_insert(ws);
        }
    }

    if args.dry_run {
        println!("\n=== Workspaces ({}) ===", unique_workspaces.len());
        for ws in unique_workspaces.values() {
            let is_git = Path::new(ws).join(".git").exists();
            println!("  {ws} (git={is_git})");
        }
        println!("\n=== Conversations ({}) ===", rows.len());
        let mut total_turns = 0usize;
        let mut missing_tx = 0usize;
        let mut missing_db = 0usize;
        for row in &rows {
            let fallback_ms = parse_timestamp_ms(&row.last_modified_raw, Utc::now().timestamp_millis());
            let tx_path = brain_dir
                .join(&row.conversation_id)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            let db_path = conv_src_dir.join(format!("{}.db", row.conversation_id));
            let (turns, total_vis) = parse_transcript(&tx_path, fallback_ms);
            if !tx_path.is_file() {
                missing_tx += 1;
            }
            if !db_path.is_file() {
                missing_db += 1;
            }
            total_turns += turns.len();
            let ws_disp = decode_workspace_dir(&row.workspace_uris).unwrap_or_else(|| "~".into());
            let title_disp = if row.title.trim().is_empty() {
                row.conversation_id.chars().take(8).collect::<String>()
            } else {
                row.title.trim().to_string()
            };
            println!(
                "  {} | kept={:3}/{:3} | steps={:5} | db={} | ws={} | {}",
                &row.conversation_id[..8.min(row.conversation_id.len())],
                turns.len(),
                total_vis,
                row.step_count,
                if db_path.is_file() { "yes" } else { "NO" },
                ws_disp,
                title_disp
            );
        }
        println!(
            "\nDRY RUN summary: {} workspaces, {} chats, {} total kept turns, missing_tx={}, missing_db={}",
            unique_workspaces.len(),
            rows.len(),
            total_turns,
            missing_tx,
            missing_db
        );
        return Ok(());
    }

    // Live import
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
        let space_id = format!("agy-sp-{}", &hash[..12]);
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
    let mut total_turns_written = 0usize;
    let mut dbs_copied = 0usize;
    let mut dbs_skipped = 0usize;
    let mut warnings: Vec<String> = Vec::new();

    for row in &rows {
        let uuid = &row.conversation_id;
        let chat_id = format!("agy-{uuid}");

        if !args.no_db_copy {
            let src_db = conv_src_dir.join(format!("{uuid}.db"));
            let dst_db = acp_conv_dir.join(format!("{uuid}.db"));
            match copy_conversation_db(&src_db, &dst_db, args.force) {
                Ok(true) => dbs_copied += 1,
                Ok(false) => dbs_skipped += 1,
                Err(err) => warnings.push(format!("db copy {uuid}: {err}")),
            }
        }

        if existing_chat_ids.contains(&chat_id) && !args.force {
            chats_skipped += 1;
            continue;
        }

        let fallback_ms = parse_timestamp_ms(&row.last_modified_raw, Utc::now().timestamp_millis());
        let tx_path = brain_dir
            .join(uuid)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let (turns, total_vis) = parse_transcript(&tx_path, fallback_ms);
        if turns.is_empty() && !row.preview.trim().is_empty() {
            warnings.push(format!("no parsed turns for {uuid}; using preview only"));
        }

        let doc = SessionDoc::init(&chat_id)?;
        let first_ts_ms = turns.first().map(|t| t.ts_ms).unwrap_or(fallback_ms);
        let last_ts_ms = turns.last().map(|t| t.ts_ms).unwrap_or(fallback_ms);

        if total_vis > turns.len() {
            let note_id = format!("agy-{uuid}-trunc");
            doc.push_message(&SessionMessageEntry {
                id: note_id.clone(),
                role: MessageRole::System,
                parts: vec![MessagePart::Text {
                    id: format!("{note_id}-t"),
                    text: format!(
                        "[Imported from Antigravity Desktop: showing last {} of {} visible turns; full trajectory DB attached for resume]",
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

        let mut last_preview = row.preview.trim().to_string();
        for (idx, turn) in turns.iter().enumerate() {
            let msg_id = format!("agy-{uuid}-s{}-{idx}", turn.step_index);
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

        let ws_opt = decode_workspace_dir(&row.workspace_uris);
        let (space_id, cwd_str) = match ws_opt {
            Some(ref ws) => (
                ws_to_space_id.get(&ws.to_ascii_lowercase()).cloned(),
                ws.clone(),
            ),
            None => (None, "~".to_string()),
        };

        let clean_title = {
            let t = row.title.trim();
            if t.is_empty() {
                format!("AGY {}", &uuid[..8.min(uuid.len())])
            } else {
                t.to_string()
            }
        };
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
            archived: false,
            cwd: Some(cwd_str.clone()),
            branch: None,
            checkout_id: None,
            source_context: None,
            config: Some(ChatConfig {
                harness: HarnessId::Antigravity,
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
            harness_session_id: Some(uuid.clone()),
            harness_session_cwd: Some(cwd_str),
            harness_session_harness: Some("antigravity".to_string()),
            space_id,
            last_seen_at: Some(ms_to_utc(last_ts_ms)),
            room_gen: None,
            parent_chat_id: None,
            child_kind: None,
            sleep: None,
        };
        registry.upsert_chat(&chat)?;
        chats_imported += 1;
    }

    let reg_bytes = registry.to_bytes()?;
    store.save_snapshot_base(REGISTRY_DOC_ID, &reg_bytes)?;

    println!(
        "\nIMPORT DONE: spaces_created={spaces_created} spaces_reused={spaces_reused} \
         chats_imported={chats_imported} chats_skipped={chats_skipped} \
         turns_written={total_turns_written} dbs_copied={dbs_copied} dbs_skipped={dbs_skipped}"
    );
    if !warnings.is_empty() {
        println!("warnings ({}):", warnings.len());
        for w in &warnings {
            println!("  - {w}");
        }
    }
    Ok(())
}
