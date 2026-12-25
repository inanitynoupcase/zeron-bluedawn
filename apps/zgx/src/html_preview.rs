use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

const MAX_ENTRIES: usize = 64;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_PATH_WALK_UP: usize = 3;

pub struct PreviewHandle {
    pub url: String,
    pub token: String,
}

struct PreviewEntry {
    root_dir: PathBuf,
    entry_rel: String,
    override_html: Option<Vec<u8>>,
    rev: u64,
    updated_seq: u64,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, PreviewEntry>,
    by_id: HashMap<String, String>,
    seq: u64,
}

struct PreviewServer {
    port: u16,
    state: Arc<Mutex<State>>,
}

static SERVER: OnceLock<Result<PreviewServer, String>> = OnceLock::new();
static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

fn server() -> Result<&'static PreviewServer, String> {
    SERVER
        .get_or_init(PreviewServer::start)
        .as_ref()
        .map_err(Clone::clone)
}

pub fn register(
    preview_id: &str,
    file_path: &str,
    workspace_root: Option<&str>,
    override_html: Option<String>,
) -> Result<PreviewHandle, String> {
    server()?.register(preview_id, file_path, workspace_root, override_html)
}

pub fn close(key: &str) {
    if let Some(Ok(srv)) = SERVER.get() {
        srv.close(key);
    }
}

impl PreviewServer {
    fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("html preview bind failed: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("html preview local_addr failed: {e}"))?
            .port();
        let state = Arc::new(Mutex::new(State::default()));
        let accept_state = Arc::clone(&state);
        std::thread::Builder::new()
            .name("zeron-html-preview".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let conn_state = Arc::clone(&accept_state);
                    let _ = std::thread::spawn(move || handle_connection(stream, &conn_state));
                }
            })
            .map_err(|e| format!("html preview thread failed: {e}"))?;
        Ok(Self { port, state })
    }

    fn register(
        &self,
        preview_id: &str,
        file_path: &str,
        workspace_root: Option<&str>,
        override_html: Option<String>,
    ) -> Result<PreviewHandle, String> {
        let canon_file = std::fs::canonicalize(file_path)
            .map_err(|e| format!("html preview file missing: {e}"))?;
        if !canon_file.is_file() {
            return Err("html preview path is not a file".into());
        }
        let root_dir = compute_preview_root(&canon_file, workspace_root.map(Path::new));
        let rel_path = canon_file
            .strip_prefix(&root_dir)
            .map_err(|_| "html preview path escapes computed root".to_string())?;
        let entry_rel = path_to_rel_slashes(rel_path);
        if entry_rel.is_empty() {
            return Err("html preview relative path is empty".into());
        }

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;

        let existing_token = if !preview_id.is_empty() {
            guard.by_id.get(preview_id).cloned()
        } else {
            None
        };
        let (token, rev) = match existing_token {
            Some(tok) => {
                let next_rev = guard.entries.get(&tok).map_or(1, |e| e.rev + 1);
                (tok, next_rev)
            }
            None => (make_token(preview_id, &canon_file), 1),
        };

        let entry = PreviewEntry {
            root_dir,
            entry_rel: entry_rel.clone(),
            override_html: override_html.map(String::into_bytes),
            rev,
            updated_seq: seq,
        };
        guard.entries.insert(token.clone(), entry);
        if !preview_id.is_empty() {
            guard.by_id.insert(preview_id.to_owned(), token.clone());
        }
        while guard.entries.len() > MAX_ENTRIES {
            let Some(oldest_tok) = guard
                .entries
                .iter()
                .min_by_key(|(_, e)| e.updated_seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            guard.entries.remove(&oldest_tok);
            guard.by_id.retain(|_, tok| tok != &oldest_tok);
        }
        drop(guard);

        let url = format!(
            "http://127.0.0.1:{}/p/{}/{}?v={rev}",
            self.port,
            token,
            encode_url_path(&entry_rel)
        );
        Ok(PreviewHandle { url, token })
    }

    fn close(&self, key: &str) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.entries.remove(key).is_some() {
            guard.by_id.retain(|_, tok| tok != key);
            return;
        }
        if let Some(tok) = guard.by_id.remove(key) {
            guard.entries.remove(&tok);
        }
    }
}

fn make_token(preview_id: &str, file: &Path) -> String {
    let mut hasher = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let count = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    hasher.update(now.to_le_bytes());
    hasher.update(Instant::now().elapsed().as_nanos().to_le_bytes());
    hasher.update(count.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(preview_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(file.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn normal_component_count(path: &Path) -> usize {
    path.components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count()
}

fn path_to_rel_slashes(rel: &Path) -> String {
    let mut parts = Vec::new();
    for c in rel.components() {
        if let Component::Normal(s) = c {
            parts.push(s.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

fn find_gemini_conv_dir(canonical_file: &Path) -> Option<PathBuf> {
    for anc in canonical_file.ancestors() {
        let Some(parent) = anc.parent() else {
            continue;
        };
        if !parent
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("brain"))
        {
            continue;
        }
        let Some(grand) = parent.parent() else {
            continue;
        };
        let is_gemini = grand.file_name().is_some_and(|n| {
            n.eq_ignore_ascii_case("antigravity-acp")
                || n.eq_ignore_ascii_case("antigravity")
                || n.eq_ignore_ascii_case(".gemini")
        });
        if is_gemini && canonical_file.starts_with(anc) {
            return Some(anc.to_path_buf());
        }
    }
    None
}

fn blocked_ancestors() -> Vec<PathBuf> {
    let mut blocked = Vec::new();
    for var in ["USERPROFILE", "HOME"] {
        if let Some(val) = std::env::var_os(var).filter(|v| !v.is_empty())
            && let Ok(home) = std::fs::canonicalize(val)
        {
            if let Some(parent) = home.parent() {
                blocked.push(parent.to_path_buf());
            }
            blocked.push(home);
        }
    }
    blocked
}

fn is_safe_ancestor(dir: &Path, blocked: &[PathBuf]) -> bool {
    if dir.parent().is_none() {
        return false;
    }
    if cfg!(windows) && normal_component_count(dir) <= 1 {
        return false;
    }
    !blocked.iter().any(|b| b == dir)
}

fn compute_preview_root(canonical_file: &Path, workspace_root: Option<&Path>) -> PathBuf {
    let file_dir = canonical_file.parent().unwrap_or(canonical_file);
    if let Some(ws) = workspace_root
        && let Ok(canon_ws) = std::fs::canonicalize(ws)
        && canonical_file.starts_with(&canon_ws)
    {
        return canon_ws;
    }
    if let Some(conv_dir) = find_gemini_conv_dir(canonical_file) {
        return conv_dir;
    }
    let blocked = blocked_ancestors();
    let mut best = file_dir.to_path_buf();
    let mut cur = file_dir;
    for _ in 0..MAX_PATH_WALK_UP {
        let Some(parent) = cur.parent() else {
            break;
        };
        if !is_safe_ancestor(parent, &blocked) {
            break;
        }
        best = parent.to_path_buf();
        cur = parent;
    }
    best
}

fn encode_url_path(rel: &str) -> String {
    let mut out = String::with_capacity(rel.len());
    for byte in rel.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return None;
            }
            out.push(decoded);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return None;
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn normalize_rel_segments(decoded: &str) -> Result<Vec<String>, u16> {
    let mut segments: Vec<String> = Vec::new();
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(403);
                }
            }
            s => {
                if s.contains('\\') || s.contains('\0') || s.contains(':') {
                    return Err(403);
                }
                segments.push(s.to_owned());
            }
        }
    }
    Ok(segments)
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs" | "cjs") => "text/javascript; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("bmp") => "image/bmp",
        Some("otf") => "font/otf",
        Some("ttf") => "font/ttf",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("wasm") => "application/wasm",
        Some("xml") => "application/xml; charset=utf-8",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    }
}

fn write_response(
    stream: &mut TcpStream,
    code: u16,
    content_type: Option<&str>,
    body: &[u8],
    send_body: bool,
) {
    let mut head = format!(
        "HTTP/1.1 {code} {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nConnection: close\r\n",
        status_text(code)
    );
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let _ = stream.write_all(head.as_bytes());
    if send_body && !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.take(MAX_HEADER_BYTES as u64));
    let mut request_line = String::new();
    let n = reader.read_line(&mut request_line).ok()?;
    if n == 0 {
        return None;
    }
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).ok()?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }
    Some(request_line)
}

fn handle_connection(mut stream: TcpStream, state: &Mutex<State>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Some(request_line) = read_request_line(&mut stream) else {
        return;
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(raw_target), Some(_version)) =
        (parts.next(), parts.next(), parts.next())
    else {
        write_response(&mut stream, 400, Some("text/plain; charset=utf-8"), b"bad request", true);
        return;
    };
    if method == "OPTIONS" {
        write_response(&mut stream, 204, None, b"", false);
        return;
    }
    let send_body = match method {
        "GET" => true,
        "HEAD" => false,
        _ => {
            write_response(&mut stream, 405, Some("text/plain; charset=utf-8"), b"method not allowed", true);
            return;
        }
    };

    let target = raw_target.split(['?', '#']).next().unwrap_or(raw_target);
    if target == "/favicon.ico" {
        write_response(&mut stream, 204, None, b"", false);
        return;
    }
    let Some(after_prefix) = target.strip_prefix("/p/") else {
        write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
        return;
    };
    let Some((token, raw_rest)) = after_prefix.split_once('/') else {
        write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
        return;
    };

    let (root_dir, entry_rel, override_html) = {
        let guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.entries.get(token) else {
            write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
            return;
        };
        (entry.root_dir.clone(), entry.entry_rel.clone(), entry.override_html.clone())
    };

    let Some(decoded) = percent_decode_path(raw_rest) else {
        write_response(&mut stream, 400, Some("text/plain; charset=utf-8"), b"bad path", send_body);
        return;
    };
    let segments = match normalize_rel_segments(&decoded) {
        Ok(segs) => segs,
        Err(code) => {
            write_response(&mut stream, code, Some("text/plain; charset=utf-8"), b"forbidden", send_body);
            return;
        }
    };
    let norm_rel = segments.join("/");
    if norm_rel == entry_rel
        && let Some(bytes) = override_html
    {
        write_response(&mut stream, 200, Some("text/html; charset=utf-8"), &bytes, send_body);
        return;
    }

    let mut candidate = root_dir.clone();
    for seg in &segments {
        candidate.push(seg);
    }
    let Ok(canon_target) = std::fs::canonicalize(&candidate) else {
        write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
        return;
    };
    if !canon_target.starts_with(&root_dir) {
        write_response(&mut stream, 403, Some("text/plain; charset=utf-8"), b"forbidden", send_body);
        return;
    }
    if !canon_target.is_file() {
        write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
        return;
    }
    let Ok(bytes) = std::fs::read(&canon_target) else {
        write_response(&mut stream, 404, Some("text/plain; charset=utf-8"), b"not found", send_body);
        return;
    };
    let mime = mime_for_path(&canon_target);
    write_response(&mut stream, 200, Some(mime), &bytes, send_body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_get(url: &str) -> (u16, String, Vec<u8>) {
        let rest = url.strip_prefix("http://").unwrap();
        let (addr, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .write_all(format!("GET /{path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes())
            .unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..sep]).into_owned();
        let body = raw[sep + 4..].to_vec();
        let status = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        (status, head, body)
    }

    #[test]
    fn mime_types_cover_fonts_and_media() {
        assert_eq!(mime_for_path(Path::new("a.otf")), "font/otf");
        assert_eq!(mime_for_path(Path::new("a.OTF")), "font/otf");
        assert_eq!(mime_for_path(Path::new("a.woff2")), "font/woff2");
        assert_eq!(mime_for_path(Path::new("a.woff")), "font/woff");
        assert_eq!(mime_for_path(Path::new("a.ttf")), "font/ttf");
        assert_eq!(mime_for_path(Path::new("a.svg")), "image/svg+xml");
        assert_eq!(mime_for_path(Path::new("a.webp")), "image/webp");
        assert_eq!(mime_for_path(Path::new("a.png")), "image/png");
        assert_eq!(mime_for_path(Path::new("a.jpg")), "image/jpeg");
        assert_eq!(mime_for_path(Path::new("a.css")), "text/css; charset=utf-8");
        assert_eq!(mime_for_path(Path::new("a.js")), "text/javascript; charset=utf-8");
        assert_eq!(mime_for_path(Path::new("a.html")), "text/html; charset=utf-8");
    }

    #[test]
    fn serves_parent_relative_otf_font_and_dirty_override_and_blocks_escape() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("fonts")).unwrap();
        std::fs::create_dir_all(root.join("out")).unwrap();
        let font_bytes = b"OTTO-fake-otf-font-data";
        let html_bytes = b"<!doctype html><html><body>disk</body></html>";
        std::fs::write(root.join("fonts/sample.otf"), font_bytes).unwrap();
        std::fs::write(root.join("out/index.html"), html_bytes).unwrap();

        let srv = PreviewServer::start().unwrap();
        let handle = srv
            .register(
                "test-1",
                root.join("out/index.html").to_str().unwrap(),
                Some(root.to_str().unwrap()),
                None,
            )
            .unwrap();

        let (st, head, body) = http_get(&handle.url);
        assert_eq!(st, 200);
        assert!(head.contains("Content-Type: text/html; charset=utf-8"));
        assert_eq!(body, html_bytes);

        let base = format!("http://127.0.0.1:{}/p/{}", srv.port, handle.token);
        let (st, head, body) = http_get(&format!("{base}/fonts/sample.otf"));
        assert_eq!(st, 200);
        assert!(head.contains("Content-Type: font/otf"), "head={head}");
        assert_eq!(body, font_bytes);

        let (st, head, body) = http_get(&format!("{base}/out/../fonts/sample.otf"));
        assert_eq!(st, 200);
        assert!(head.contains("Content-Type: font/otf"), "head={head}");
        assert_eq!(body, font_bytes);

        let (st, _, _) = http_get(&format!("{base}/../../etc/passwd"));
        assert_eq!(st, 403);

        let dirty = srv
            .register(
                "test-1",
                root.join("out/index.html").to_str().unwrap(),
                Some(root.to_str().unwrap()),
                Some("<h1>edited</h1>".into()),
            )
            .unwrap();
        assert_eq!(dirty.token, handle.token);
        let (st, head, body) = http_get(&dirty.url);
        assert_eq!(st, 200);
        assert!(head.contains("Content-Type: text/html; charset=utf-8"));
        assert_eq!(body, b"<h1>edited</h1>");

        let (st, head, body) = http_get(&format!("{base}/fonts/sample.otf"));
        assert_eq!(st, 200);
        assert!(head.contains("Content-Type: font/otf"));
        assert_eq!(body, font_bytes);

        srv.close(&handle.token);
        let (st, _, _) = http_get(&handle.url);
        assert_eq!(st, 404);
    }

    #[test]
    fn preview_root_clamps_brain_and_never_exposes_home_or_drive_root() {
        let dir = tempfile::tempdir().unwrap();
        let conv = dir.path().join("antigravity-acp").join("brain").join("conv-123");
        let html = conv.join("scratch").join("demo").join("out").join("index.html");
        std::fs::create_dir_all(html.parent().unwrap()).unwrap();
        std::fs::write(&html, b"ok").unwrap();
        let canon_html = std::fs::canonicalize(&html).unwrap();
        let canon_conv = std::fs::canonicalize(&conv).unwrap();
        assert_eq!(compute_preview_root(&canon_html, None), canon_conv);

        let blocked = blocked_ancestors();
        for b in &blocked {
            assert!(!is_safe_ancestor(b, &blocked));
        }
        #[cfg(windows)]
        {
            assert!(!is_safe_ancestor(Path::new(r"\\?\C:\"), &blocked));
            assert!(!is_safe_ancestor(Path::new(r"\\?\C:\Users"), &blocked));
            assert!(is_safe_ancestor(Path::new(r"\\?\C:\work\proj"), &blocked));
        }
    }
}
