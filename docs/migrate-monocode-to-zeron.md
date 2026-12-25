# Runbook cho Agent: Chuyển toàn bộ dữ liệu từ MonoCode sang Zeron Custom (`v0.3.39`)

> Tài liệu này viết riêng để giao trực tiếp cho **AI agent trên máy đích** (đang cài MonoCode `com.monocode.desktop`). Làm tuần tự từng Phase, kiểm tra output mỗi bước rồi báo cáo kết quả theo checklist ở Phase 4.

---

## 0. Quy tắc an toàn bắt buộc

1. **Không xóa, không sửa dữ liệu MonoCode gốc** (`%APPDATA%\com.monocode.desktop\`). Mọi thao tác đọc DB phải qua bản snapshot backup (`sqlite3.backup()`), tốt nhất đóng MonoCode trước khi chạy export.
2. **Không in / không log bí mật**: tuyệt đối không `cat`/`type`/print nội dung token từ `.credentials.json`, `auth.json`, `.claude.json` (trừ metadata công khai `oauthAccount`), `mcp-local-servers.json`, `voice-gemini-key`, hay GitHub PAT.
3. **Không ghi trực tiếp vào `docs.sqlite3` của Zeron bằng Python/SQL**: `docs.sqlite3` lưu binary Loro CRDT (`RegistryDoc` + `SessionDoc`). Chèn SQL thô sẽ làm hỏng sync.
4. **Khóa auto-update bản chính chủ**: luôn mở Zeron bằng `Launch-Zeron.cmd` (đã set `ZERON_AUTO_UPDATE=0`) và xóa `zeron-update.json` nếu tồn tại cạnh `zeron.exe`.

---

## 1. Bản đồ dữ liệu MonoCode ↔ Zeron Custom

| Thành phần | Vị trí trên MonoCode | Vị trí / hành vi trên Zeron Custom | Cần làm gì |
|---|---|---|---|
| **CLI auth mặc định** (`claude`, `codex`, `opencode`, `cursor`, `grok`, `pi`, `hermes`, `devin`, `antigravity`) | `~/.claude/`, `~/.claude.json`, `~/.codex/auth.json`, `~/.local/share/opencode/auth.json`, `~/.cursor/`, `~/.grok/`, `~/.pi/agent`, `~/.hermes`, `%APPDATA%\devin\credentials.toml`, `~/.gemini/` | Dùng chung đúng các thư mục CLI gốc | **Không cần copy** |
| **Skills & Rules** | `~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`, `.claude/`, `.agents/`, `AGENTS.md`, `CLAUDE.md` | Agent CLI trong Zeron tự đọc nguyên vẹn | **Không cần copy** |
| **MCP cấu hình riêng cho CLI** | `~/.claude.json` (`claude mcp`), `~/.codex/config.toml` (`codex mcp`), `~/.cursor/mcp.json`, `~/.config/opencode/opencode.json` (và config cấp project) | CLI trong Zeron tự nạp nguyên vẹn | **Không cần copy** (chỉ inventory; tùy chọn gom vào Zeron MCP local store) |
| **Git Worktrees** | `<repo>-worktrees/` trên đĩa | Zeron nhận qua `git worktree list` | **Không cần copy** |
| **Projects / Workspaces** | `monocode.db` → `sessions.cwd` + `workspace_snapshot` | Registry Spaces trong Zeron + `%LOCALAPPDATA%\Zeron\peer-search-roots.json` | **Export → thêm project & merge `peer-search-roots.json`** |
| **Sessions (lịch sử chat)** | `monocode.db` → bảng `sessions` (`blocks_json`, `provider_session_id`) | Export Markdown + manifest (giữ `provider_session_id` để `--resume`) | **Export → đọc tiếp hoặc import Rust** |
| **Notes & Artifacts (+ ảnh)** | `monocode.db` → bảng `notes` + `note-assets\<note_id>\*` | Thư mục Markdown + `./assets/<note_id>/` mở thẳng trong Zeron preview pane | **Export + rewrite link ảnh** |
| **Automations** | `monocode.db` → bảng `automations` (nếu có) | Export JSON + Markdown tham chiếu | **Export** |
| **Tài khoản phụ multi-account** | `%APPDATA%\com.monocode.desktop\provider-accounts\{claude,codex}\<account_id>\` (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`) | `%LOCALAPPDATA%\Zeron\agent-accounts\{claude-code,codex}\<slot_id>.json` (format `Slot` JSON **khác hoàn toàn**) | **Inventory không token → re-link qua `Settings -> Accounts`** |
| **MCP từ Claude Desktop** (tùy chọn) | `%APPDATA%\Claude\claude_desktop_config.json` | `Settings -> MCP` hoặc `mcp-local-servers.json` | **Inventory → thêm lại nếu cần** |

Đường dẫn dữ liệu gốc của MonoCode theo OS:
- **Windows:** `%APPDATA%\com.monocode.desktop\`
- **macOS:** `~/Library/Application Support/com.monocode.desktop/`
- **Linux:** `~/.local/share/com.monocode.desktop/`

---

## 2. Phase 1 — Cài Zeron Custom `v0.3.39` (không cần Tailscale)

Gói prebuilt public release: `inanitynoupcase/zeron-bluedawn` (Windows x64 & macOS Apple Silicon).

Cách nhanh nhất (không dính SmartScreen / Gatekeeper):
- **Windows:** `irm https://zeron.bluedawn.cloud/install.ps1 | iex`
- **macOS:** `curl -fsSL https://zeron.bluedawn.cloud/install.sh | sh`

Hoặc dùng `install-standalone.ps1` nếu cài offline:
```powershell
powershell -ExecutionPolicy Bypass -File .\install-standalone.ps1 -InstallDir D:\Zeron -ArchivePath .\zeron-custom-<ver>-win-x64.tar.gz
```

Kiểm tra cài đặt (bắt buộc dùng `Start-Process -Wait` vì `zeron.exe` là binary GUI):
```powershell
$p = Start-Process -FilePath 'D:\Zeron\zeron.exe' -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
Write-Output "VERIFY_EXIT=$($p.ExitCode)"
Get-Content 'D:\Zeron\zeron-update.json'   # phải trỏ https://zeron.bluedawn.cloud/win
```

> **Linux / Intel Mac:** clone public repo `inanitynoupcase/zeron-bluedawn` và build bằng `cargo build --release --locked`.

---

## 3. Phase 2 — Backup & Export toàn bộ dữ liệu MonoCode

1. **Đóng MonoCode** (nếu được) để DB flush sạch WAL. Script bên dưới vẫn dùng `sqlite3.backup()` nên an toàn ngay cả khi DB đang ở chế độ WAL.
2. Tạo thư mục `D:\Zeron-Migration\`, lưu script Python 3 (stdlib-only, không cần `pip install`) bên dưới thành `D:\Zeron-Migration\export_monocode.py` rồi chạy:
   ```powershell
   python D:\Zeron-Migration\export_monocode.py --out D:\Zeron-Migration
   ```
   (Nếu MonoCode đặt ở vị trí khác, truyền `--monocode-dir "<path>"`.)

```python
#!/usr/bin/env python3
"""Safe read-only exporter from MonoCode (com.monocode.desktop) for Zeron Custom.

Stdlib-only. Never mutates MonoCode data and never writes secrets/tokens.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import shutil
import sqlite3
import sys
from pathlib import Path
from typing import Any


SECRET_KEY_RE = re.compile(
    r"(token|secret|password|apikey|api_key|authorization|bearer|credential|cookie|private_key)",
    re.IGNORECASE,
)
NOTE_ASSET_RE = re.compile(r"(?<!\w)/note-assets/([^/\s)\"']+)/([^/\s)\"']+)")
ROOT_ID_RE = re.compile(r"[^A-Za-z0-9_-]+")
PATH_KEYS = {"cwd", "path", "root", "rootPath", "projectPath", "worktreeCwd", "sourceCwd"}


def default_monocode_dir() -> Path:
    if sys.platform == "win32":
        appdata = os.environ.get("APPDATA") or str(Path.home() / "AppData" / "Roaming")
        return Path(appdata) / "com.monocode.desktop"
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support" / "com.monocode.desktop"
    xdg = os.environ.get("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
    return Path(xdg) / "com.monocode.desktop"


def slugify(value: str, max_len: int = 48) -> str:
    s = ROOT_ID_RE.sub("-", value.strip()).strip("-_").lower()
    if not s:
        s = "item"
    return s[:max_len].strip("-_") or "item"


def ms_to_iso(value: Any) -> str:
    if value is None:
        return ""
    try:
        ts = float(value)
        if ts > 1e12:
            ts /= 1000.0
        return dt.datetime.fromtimestamp(ts, tz=dt.timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")
    except (TypeError, ValueError, OSError):
        return str(value)


def ms_to_date(value: Any) -> str:
    try:
        ts = float(value)
        if ts > 1e12:
            ts /= 1000.0
        return dt.datetime.fromtimestamp(ts, tz=dt.timezone.utc).strftime("%Y-%m-%d")
    except (TypeError, ValueError, OSError):
        return "unknown-date"


def table_columns(conn: sqlite3.Connection, table: str) -> set[str]:
    rows = conn.execute(f"PRAGMA table_info({table})").fetchall()
    return {str(r[1]) for r in rows}


def table_exists(conn: sqlite3.Connection, table: str) -> bool:
    row = conn.execute(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)
    ).fetchone()
    return row is not None


def backup_db(src_db: Path, dst_db: Path) -> None:
    dst_db.parent.mkdir(parents=True, exist_ok=True)
    uri = f"file:{src_db.as_posix()}?mode=ro"
    try:
        src = sqlite3.connect(uri, uri=True, timeout=5.0)
    except sqlite3.OperationalError:
        src = sqlite3.connect(str(src_db), timeout=5.0)
    try:
        dst = sqlite3.connect(str(dst_db))
        try:
            src.backup(dst)
        finally:
            dst.close()
    finally:
        src.close()


def extract_paths_from_json(node: Any, out: set[str]) -> None:
    if isinstance(node, dict):
        for k, v in node.items():
            if k in PATH_KEYS and isinstance(v, str) and v.strip():
                out.add(v.strip())
            else:
                extract_paths_from_json(v, out)
    elif isinstance(node, list):
        for item in node:
            extract_paths_from_json(item, out)


def extract_text_from_content(content: Any) -> str:
    if isinstance(content, str):
        return content.strip()
    if isinstance(content, list):
        parts: list[str] = []
        for item in content:
            if isinstance(item, str):
                if item.strip():
                    parts.append(item.strip())
            elif isinstance(item, dict):
                t = item.get("text") or item.get("content") or item.get("markdown")
                if isinstance(t, str) and t.strip():
                    parts.append(t.strip())
        return "\n\n".join(parts).strip()
    if isinstance(content, dict):
        for key in ("text", "content", "markdown", "message"):
            v = content.get(key)
            if isinstance(v, str) and v.strip():
                return v.strip()
    return ""


def render_blocks_markdown(blocks_raw: str) -> tuple[str, int]:
    try:
        blocks = json.loads(blocks_raw or "[]")
    except json.JSONDecodeError:
        return ("_(blocks_json không parse được; xem backup/monocode.db)_\n", 0)
    if not isinstance(blocks, list):
        return ("_(blocks_json không phải list)_\n", 0)

    out: list[str] = []
    turns = 0
    for block in blocks:
        if not isinstance(block, dict):
            continue
        role = str(block.get("role") or block.get("type") or block.get("kind") or "entry").lower()
        if role in ("user", "human"):
            text = extract_text_from_content(block.get("text") or block.get("content") or block.get("parts"))
            if text:
                out.append(f"## User\n\n{text}\n")
                turns += 1
        elif role in ("assistant", "model", "agent"):
            text = extract_text_from_content(block.get("text") or block.get("content") or block.get("parts"))
            if text:
                out.append(f"## Assistant\n\n{text}\n")
                turns += 1
        elif role in ("tool", "tool_call", "tool_use", "tool_result"):
            name = block.get("name") or block.get("tool") or block.get("toolName") or "tool"
            out.append(f"> Tool: `{name}`\n")
        elif role in ("system", "notice", "status"):
            text = extract_text_from_content(block.get("text") or block.get("content"))
            if text:
                out.append(f"> System: {text[:400]}\n")
        else:
            text = extract_text_from_content(block.get("text") or block.get("content"))
            if text:
                out.append(f"### {role}\n\n{text}\n")
                turns += 1
    return ("\n".join(out), turns)


def yaml_escape(value: Any) -> str:
    return json.dumps(str(value or ""), ensure_ascii=False)


def export_projects(conn: sqlite3.Connection, out_dir: Path) -> tuple[list[dict[str, Any]], dict[str, str]]:
    raw_paths: set[str] = set()
    if table_exists(conn, "sessions"):
        cols = table_columns(conn, "sessions")
        if "cwd" in cols:
            for (cwd,) in conn.execute("SELECT DISTINCT cwd FROM sessions WHERE cwd IS NOT NULL AND cwd != ''"):
                raw_paths.add(str(cwd).strip())
        if "worktree_cwd" in cols:
            for (wcwd,) in conn.execute(
                "SELECT DISTINCT worktree_cwd FROM sessions WHERE worktree_cwd IS NOT NULL AND worktree_cwd != ''"
            ):
                raw_paths.add(str(wcwd).strip())
    if table_exists(conn, "workspace_snapshot"):
        for (snap_raw,) in conn.execute("SELECT snapshot_json FROM workspace_snapshot"):
            try:
                extract_paths_from_json(json.loads(snap_raw or "{}"), raw_paths)
            except json.JSONDecodeError:
                pass

    projects: list[dict[str, Any]] = []
    seen_norm: set[str] = set()
    used_ids: set[str] = set()
    path_to_slug: dict[str, str] = {}
    roots: list[dict[str, str]] = []

    def alloc_id(base_name: str) -> str:
        base = slugify(base_name, max_len=56)
        cand = base
        idx = 2
        while cand in used_ids:
            suffix = f"-{idx}"
            cand = f"{base[:64 - len(suffix)]}{suffix}"
            idx += 1
        used_ids.add(cand)
        return cand

    for raw in sorted(raw_paths, key=lambda p: p.lower()):
        norm = os.path.normpath(raw)
        key = norm.lower()
        if key in seen_norm:
            continue
        seen_norm.add(key)
        p = Path(norm)
        exists = p.is_dir()
        label = p.name or norm.replace(":", "").replace("\\", "-")
        root_id = alloc_id(label)
        projects.append(
            {
                "id": root_id,
                "label": label,
                "path": norm,
                "exists": exists,
                "isGit": (p / ".git").exists() if exists else False,
            }
        )
        path_to_slug[raw] = root_id
        if exists and p.is_absolute():
            roots.append({"id": root_id, "label": label, "path": str(p.resolve())})

    # Include migration output itself so exported notes/sessions are searchable cross-device.
    mig_resolved = str(out_dir.resolve())
    if mig_resolved.lower() not in seen_norm:
        roots.append(
            {
                "id": alloc_id("zeron-migration"),
                "label": "Zeron Migration",
                "path": mig_resolved,
            }
        )

    (out_dir / "projects.json").write_text(
        json.dumps(projects, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (out_dir / "peer-search-roots.candidate.json").write_text(
        json.dumps({"roots": roots}, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    return projects, path_to_slug


def export_sessions(conn: sqlite3.Connection, out_dir: Path, path_to_slug: dict[str, str]) -> int:
    if not table_exists(conn, "sessions"):
        return 0
    cols = table_columns(conn, "sessions")
    wanted = [
        "id",
        "cwd",
        "harness",
        "model",
        "title",
        "provider_session_id",
        "provider_account_id",
        "blocks_json",
        "branch",
        "worktree_cwd",
        "archived",
        "pinned",
        "created_at",
        "updated_at",
    ]
    selected = [c for c in wanted if c in cols]
    order_col = "updated_at DESC" if "updated_at" in cols else "rowid DESC"
    rows = conn.execute(f"SELECT {', '.join(selected)} FROM sessions ORDER BY {order_col}").fetchall()

    sessions_root = out_dir / "sessions"
    sessions_root.mkdir(parents=True, exist_ok=True)
    manifest: list[dict[str, Any]] = []
    index_lines = [
        "# MonoCode Exported Sessions",
        "",
        "| Updated | Project | Harness | Title | Provider Session ID | File |",
        "|---|---|---|---|---|---|",
    ]

    for row in rows:
        rec = dict(zip(selected, row))
        sid = str(rec.get("id") or "")
        cwd = str(rec.get("cwd") or "")
        proj_slug = path_to_slug.get(cwd) or slugify(Path(cwd).name if cwd else "no-project")
        proj_dir = sessions_root / proj_slug
        proj_dir.mkdir(parents=True, exist_ok=True)

        title = str(rec.get("title") or sid[:8] or "untitled").strip()
        date_str = ms_to_date(rec.get("updated_at") or rec.get("created_at"))
        fname = f"{date_str}_{slugify(title, 40)}_{slugify(sid[:8], 8)}.md"
        fpath = proj_dir / fname

        body_md, turn_count = render_blocks_markdown(str(rec.get("blocks_json") or "[]"))
        fm_lines = [
            "---",
            f"id: {yaml_escape(sid)}",
            f"title: {yaml_escape(title)}",
            f"cwd: {yaml_escape(cwd)}",
            f"harness: {yaml_escape(rec.get('harness'))}",
            f"model: {yaml_escape(rec.get('model'))}",
            f"provider_session_id: {yaml_escape(rec.get('provider_session_id'))}",
            f"provider_account_id: {yaml_escape(rec.get('provider_account_id'))}",
            f"branch: {yaml_escape(rec.get('branch'))}",
            f"worktree_cwd: {yaml_escape(rec.get('worktree_cwd'))}",
            f"archived: {bool(rec.get('archived'))}",
            f"pinned: {bool(rec.get('pinned'))}",
            f"created_at: {yaml_escape(ms_to_iso(rec.get('created_at')))}",
            f"updated_at: {yaml_escape(ms_to_iso(rec.get('updated_at')))}",
            f"turns: {turn_count}",
            "---",
            "",
            f"# {title}",
            "",
            body_md,
        ]
        fpath.write_text("\n".join(fm_lines), encoding="utf-8")

        rel = fpath.relative_to(sessions_root).as_posix()
        manifest.append(
            {
                "id": sid,
                "title": title,
                "cwd": cwd,
                "harness": rec.get("harness"),
                "model": rec.get("model"),
                "provider_session_id": rec.get("provider_session_id"),
                "provider_account_id": rec.get("provider_account_id"),
                "branch": rec.get("branch"),
                "worktree_cwd": rec.get("worktree_cwd"),
                "archived": bool(rec.get("archived")),
                "pinned": bool(rec.get("pinned")),
                "turns": turn_count,
                "updated_at": ms_to_iso(rec.get("updated_at")),
                "markdown": f"sessions/{rel}",
            }
        )
        safe_title = title.replace("|", "\\|")
        psid = str(rec.get("provider_session_id") or "")
        index_lines.append(
            f"| {date_str} | `{proj_slug}` | `{rec.get('harness') or ''}` | {safe_title} | `{psid}` | [{rel}](./{rel}) |"
        )

    (sessions_root / "INDEX.md").write_text("\n".join(index_lines) + "\n", encoding="utf-8")
    (out_dir / "sessions-manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    return len(manifest)


def export_notes(conn: sqlite3.Connection, monocode_dir: Path, out_dir: Path) -> tuple[int, int]:
    if not table_exists(conn, "notes"):
        return 0, 0
    cols = table_columns(conn, "notes")
    wanted = [
        "id",
        "slug",
        "title",
        "body",
        "source_session_id",
        "source_cwd",
        "tags_json",
        "content_kind",
        "artifact_kind",
        "created_at",
        "updated_at",
    ]
    selected = [c for c in wanted if c in cols]
    order_col = "updated_at DESC" if "updated_at" in cols else "rowid DESC"
    rows = conn.execute(f"SELECT {', '.join(selected)} FROM notes ORDER BY {order_col}").fetchall()

    notes_dir = out_dir / "notes"
    assets_dst_root = notes_dir / "assets"
    assets_src_root = monocode_dir / "note-assets"
    notes_dir.mkdir(parents=True, exist_ok=True)

    assets_copied = 0
    for row in rows:
        rec = dict(zip(selected, row))
        nid = str(rec.get("id") or "")
        title = str(rec.get("title") or rec.get("slug") or nid[:8] or "note").strip()
        slug = slugify(str(rec.get("slug") or title), 48)
        body = str(rec.get("body") or "")

        # Rewrite MonoCode `/note-assets/<note_id>/<file>` links to relative `./assets/<note_id>/<file>`.
        body = NOTE_ASSET_RE.sub(r"./assets/\1/\2", body)

        src_asset_dir = assets_src_root / nid
        if src_asset_dir.is_dir():
            dst_asset_dir = assets_dst_root / nid
            dst_asset_dir.mkdir(parents=True, exist_ok=True)
            for item in src_asset_dir.iterdir():
                if item.is_file():
                    shutil.copy2(item, dst_asset_dir / item.name)
                    assets_copied += 1

        try:
            tags = json.loads(str(rec.get("tags_json") or "[]"))
        except json.JSONDecodeError:
            tags = []

        fm = [
            "---",
            f"id: {yaml_escape(nid)}",
            f"title: {yaml_escape(title)}",
            f"content_kind: {yaml_escape(rec.get('content_kind') or 'note')}",
            f"artifact_kind: {yaml_escape(rec.get('artifact_kind'))}",
            f"source_cwd: {yaml_escape(rec.get('source_cwd'))}",
            f"source_session_id: {yaml_escape(rec.get('source_session_id'))}",
            f"tags: {json.dumps(tags, ensure_ascii=False)}",
            f"created_at: {yaml_escape(ms_to_iso(rec.get('created_at')))}",
            f"updated_at: {yaml_escape(ms_to_iso(rec.get('updated_at')))}",
            "---",
            "",
            f"# {title}",
            "",
            body,
            "",
        ]
        (notes_dir / f"{slug}_{slugify(nid[:8], 8)}.md").write_text("\n".join(fm), encoding="utf-8")

    return len(rows), assets_copied


def export_automations(conn: sqlite3.Connection, out_dir: Path) -> int:
    if not table_exists(conn, "automations"):
        (out_dir / "automations.md").write_text("# Automations\n\n_(không có bảng automations trong monocode.db)_\n", encoding="utf-8")
        return 0
    cur = conn.execute("SELECT * FROM automations")
    col_names = [d[0] for d in cur.description]
    rows = [dict(zip(col_names, r)) for r in cur.fetchall()]
    (out_dir / "automations.json").write_text(
        json.dumps(rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    lines = ["# MonoCode Automations", ""]
    for item in rows:
        name = item.get("name") or item.get("id") or "automation"
        lines.extend(
            [
                f"## {name}",
                f"- **Enabled:** `{item.get('enabled')}`",
                f"- **Harness / Model:** `{item.get('harness')}` / `{item.get('model')}`",
                f"- **CWD:** `{item.get('cwd')}`",
                f"- **Schedule:** `{item.get('trigger_kind')}` `{item.get('schedule_kind')}` `{item.get('time')}`",
                "",
                "```text",
                str(item.get("prompt") or ""),
                "```",
                "",
            ]
        )
    (out_dir / "automations.md").write_text("\n".join(lines), encoding="utf-8")
    return len(rows)


def read_json_safe(path: Path) -> dict[str, Any] | None:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else None
    except (OSError, json.JSONDecodeError):
        return None


def export_accounts_inventory(monocode_dir: Path, out_dir: Path) -> int:
    lines = [
        "# MonoCode Secondary Accounts Inventory (no tokens)",
        "",
        "Các tài khoản dưới đây cần **re-link thủ công** qua Zeron `Settings -> Accounts`.",
        "Không copy trực tiếp thư mục `provider-accounts/` đè vào `%LOCALAPPDATA%\\Zeron\\agent-accounts\\`.",
        "",
        "| Provider | Account ID | Email / Hint | Plan | Org | Source Dir |",
        "|---|---|---|---|---|---|",
    ]
    count = 0
    pa_root = monocode_dir / "provider-accounts"
    if pa_root.is_dir():
        for prov_dir in sorted(p for p in pa_root.iterdir() if p.is_dir()):
            prov = prov_dir.name
            for acct_dir in sorted(p for p in prov_dir.iterdir() if p.is_dir()):
                email = ""
                plan = ""
                org = ""
                if prov == "claude":
                    cfg = read_json_safe(acct_dir / ".claude.json") or {}
                    oa = cfg.get("oauthAccount") if isinstance(cfg.get("oauthAccount"), dict) else {}
                    email = str(oa.get("emailAddress") or "")
                    plan = str(oa.get("organizationType") or "")
                    org = str(oa.get("organizationName") or "")
                elif prov == "codex":
                    # Never emit tokens; only note auth.json presence and non-secret email/plan if plain fields exist.
                    auth = read_json_safe(acct_dir / "auth.json") or {}
                    email = str(auth.get("email") or "(re-login via Codex/Zeron)")
                    plan = str(auth.get("plan") or "")
                lines.append(
                    f"| `{prov}` | `{acct_dir.name}` | {email} | {plan} | {org} | `{acct_dir}` |"
                )
                count += 1
    if count == 0:
        lines.append("| _(none)_ | | | | | |")
    (out_dir / "accounts-inventory.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return count


def export_mcp_inventory(out_dir: Path) -> None:
    home = Path.home()
    appdata = Path(os.environ.get("APPDATA") or (home / "AppData" / "Roaming"))
    candidates = [
        ("claude-code", home / ".claude.json"),
        ("cursor", home / ".cursor" / "mcp.json"),
        ("opencode", home / ".config" / "opencode" / "opencode.json"),
        ("claude-desktop", appdata / "Claude" / "claude_desktop_config.json"),
    ]
    lines = [
        "# MCP Servers Inventory (secrets redacted)",
        "",
        "Các MCP của `claude`, `codex`, `cursor`, `opencode` chạy tự động khi Zeron gọi CLI tương ứng.",
        "",
    ]
    for label, path in candidates:
        lines.append(f"## {label} (`{path}`)")
        if not path.is_file():
            lines.append("- _(không tìm thấy)_\n")
            continue
        data = read_json_safe(path) or {}
        servers = data.get("mcpServers") or data.get("mcp") or {}
        if isinstance(servers, dict) and servers:
            for name, cfg in sorted(servers.items()):
                if not isinstance(cfg, dict):
                    lines.append(f"- `{name}`")
                    continue
                transport = cfg.get("type") or ("http" if cfg.get("url") else "stdio")
                redacted_keys = [
                    k for k in cfg.keys() if SECRET_KEY_RE.search(k) or k in ("env", "headers", "environment")
                ]
                note = f" (has redacted fields: {', '.join(sorted(redacted_keys))})" if redacted_keys else ""
                lines.append(f"- `{name}` — transport=`{transport}`{note}")
            lines.append("")
        else:
            lines.append("- _(không thấy key `mcpServers` / `mcp`)_\n")

    codex_toml = home / ".codex" / "config.toml"
    lines.append(f"## codex (`{codex_toml}`)")
    if codex_toml.is_file():
        text = codex_toml.read_text(encoding="utf-8", errors="replace")
        names = re.findall(r"^\s*\[mcp_servers\.([^\].\s]+)\]", text, flags=re.MULTILINE)
        if names:
            for n in sorted(set(names)):
                lines.append(f"- `{n}`")
        else:
            lines.append("- _(không thấy `[mcp_servers.*]`)_")
    else:
        lines.append("- _(không tìm thấy)_")
    lines.append("")
    (out_dir / "mcp-inventory.md").write_text("\n".join(lines), encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--monocode-dir", type=Path, default=default_monocode_dir())
    parser.add_argument("--out", type=Path, default=Path(r"D:\Zeron-Migration"))
    args = parser.parse_args()

    monocode_dir: Path = args.monocode_dir
    out_dir: Path = args.out
    src_db = monocode_dir / "monocode.db"
    if not src_db.is_file():
        print(f"ERROR: không thấy {src_db}", file=sys.stderr)
        return 1

    out_dir.mkdir(parents=True, exist_ok=True)
    backup_path = out_dir / "backup" / "monocode.db"
    backup_db(src_db, backup_path)

    conn = sqlite3.connect(str(backup_path))
    try:
        projects, path_to_slug = export_projects(conn, out_dir)
        sess_n = export_sessions(conn, out_dir, path_to_slug)
        notes_n, assets_n = export_notes(conn, monocode_dir, out_dir)
        auto_n = export_automations(conn, out_dir)
    finally:
        conn.close()

    acct_n = export_accounts_inventory(monocode_dir, out_dir)
    export_mcp_inventory(out_dir)

    print(
        f"DONE: projects={len(projects)} sessions={sess_n} notes={notes_n} "
        f"note_assets={assets_n} automations={auto_n} secondary_accounts={acct_n}"
    )
    print(f"OUTPUT_DIR={out_dir.resolve()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
```

---

## 4. Phase 3 — Nạp sang Zeron Custom

1. **Khởi động & đăng nhập Zeron:**
   - Chạy `D:\Zeron\Launch-Zeron.cmd` (đã set `ZERON_AUTO_UPDATE=0`).
   - Đăng nhập tài khoản Zeron để sinh profile tại `%LOCALAPPDATA%\Zeron\orgs\<org_id>\<user_id>\` (nếu dùng local-only thì ở `%LOCALAPPDATA%\Zeron\profiles\local\`).
2. **Projects / Workspaces & `peer-search-roots.json`:**
   - Trong Zeron UI, thêm các thư mục tồn tại từ `D:\Zeron-Migration\projects.json` (`+ Add project`).
   - Copy hoặc merge `D:\Zeron-Migration\peer-search-roots.candidate.json` vào `%LOCALAPPDATA%\Zeron\peer-search-roots.json`.
   - Schema bắt buộc của `peer-search-roots.json` (giữ `id` duy nhất, khớp `^[A-Za-z0-9_-]{1,64}$`, `path` tuyệt đối và tồn tại):
     ```json
     {
       "roots": [
         { "id": "my-repo", "label": "My Repo", "path": "D:\\code\\my-repo" }
       ]
     }
     ```
3. **Tài khoản phụ (`provider-accounts`):**
   - Đọc `D:\Zeron-Migration\accounts-inventory.md`, mở `Settings -> Accounts` trong Zeron và đăng nhập/thêm lại từng tài khoản Claude/Codex phụ. Zeron tự lưu đúng schema JSON `Slot` vào `%LOCALAPPDATA%\Zeron\agent-accounts\{claude-code|codex}\<slot_id>.json`.
   - Không copy thư mục `provider-accounts\` đè vào `agent-accounts\`.
4. **MCP Servers:**
   - Các MCP khai báo riêng trong `claude`, `codex`, `cursor`, `opencode` tự hoạt động ngay.
   - Nếu muốn gom vào Zeron MCP local store dùng chung nhiều harness: thêm qua `Settings -> MCP` (hoặc khi Zeron đã tắt, ghi schema `version: 1` vào `%LOCALAPPDATA%\Zeron\orgs\<org_id>\<user_id>\mcp-local-servers.json`, với `transport`: `"stdio"|"http"|"sse"`, `authKind`: `"none"|"bearer"|"headers"|"oauth"`).
5. **Tiếp tục lịch sử chat từ MonoCode:**
   - **Cách nhanh (không cần Rust):** tạo chat mới trong đúng project ở Zeron và trỏ agent đọc file Markdown tương ứng trong `D:\Zeron-Migration\sessions\`. Với phiên cần giữ context gốc của CLI, mở terminal chạy `claude --resume <provider_session_id>` hoặc `codex resume <provider_session_id>` (ID có sẵn trong `sessions-manifest.json`).
   - **Cách đưa thẳng vào sidebar Zeron (tùy chọn, cần Rust + repo `inanitynoupcase/zeron-bluedawn`):** tham khảo `crates/engine/examples/import_monocode.rs` hoặc `import_agy.rs` để import vào `docs.sqlite3` khi Zeron đã tắt.
6. **Voice Gemini (tùy chọn):** mở `Settings -> Voice`, chọn model `gemini-3.1-flash-lite` và nhập Gemini API key (Zeron tự lưu tại `%LOCALAPPDATA%\Zeron\voice-gemini-key`).

---

## 5. Phase 4 — Checklist kiểm tra trước khi báo xong

- [ ] `D:\Zeron\zeron.exe --verify-package` (qua `Start-Process -Wait -PassThru -NoNewWindow`) trả `ExitCode == 0`.
- [ ] Không tồn tại `D:\Zeron\zeron-update.json`; đã mở thử bằng `D:\Zeron\Launch-Zeron.cmd`.
- [ ] `D:\Zeron-Migration\` có đủ: `backup\monocode.db`, `projects.json`, `peer-search-roots.candidate.json`, `sessions\INDEX.md`, `sessions-manifest.json`, `notes\`, `automations.md`, `accounts-inventory.md`, `mcp-inventory.md`.
- [ ] `%LOCALAPPDATA%\Zeron\peer-search-roots.json` là JSON hợp lệ, mọi `path` đều tuyệt đối và tồn tại.
- [ ] Đã mở thử 1 file `.md` (có ảnh nếu có) trong `D:\Zeron-Migration\notes\` bằng right preview pane của Zeron để xác nhận render markdown + ảnh `./assets/...`.
- [ ] Không có token/API key nào bị in ra log hoặc ghi vào các file Markdown.
- [ ] Thư mục gốc `%APPDATA%\com.monocode.desktop\` còn nguyên vẹn để rollback nếu cần.
