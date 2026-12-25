use anyhow::{Context, Result};
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::Duration;

const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const CLOUD_LANGUAGES: &[&str] = &[
    "vi", "en", "zh", "ja", "ko", "fr", "de", "es", "pt", "ru", "ar", "hi", "id", "th", "it",
    "nl", "pl", "tr", "uk", "sv", "da", "fi", "cs", "ro", "hu", "el",
];

#[derive(Debug, Clone)]
pub struct CloudModel {
    pub id: &'static str,
    pub name: &'static str,
    pub fallback_id: &'static str,
    pub languages: &'static [&'static str],
    pub marks: &'static [&'static str],
}

pub const CLOUD_MODELS: &[CloudModel] = &[
    CloudModel {
        id: "gemini-3.1-flash-lite",
        name: "Gemini 3.1 Flash-Lite",
        fallback_id: "gemini-3.5-flash-lite",
        languages: CLOUD_LANGUAGES,
        marks: &["provider-gemini"],
    },
    CloudModel {
        id: "gemini-3.5-flash-lite",
        name: "Gemini 3.5 Flash-Lite",
        fallback_id: "gemini-3.1-flash-lite",
        languages: CLOUD_LANGUAGES,
        marks: &["provider-gemini"],
    },
];

pub fn cloud_models() -> &'static [CloudModel] {
    CLOUD_MODELS
}

pub fn cloud_model_by_id(id: &str) -> Option<&'static CloudModel> {
    CLOUD_MODELS.iter().find(|m| m.id == id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudKeyStatus {
    pub configured: bool,
    pub source: &'static str,
    pub hint: Option<String>,
    pub saved_in_file: bool,
}

pub fn key_file_path() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|local| std::path::PathBuf::from(local).join("Zeron").join("voice-gemini-key"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| std::path::PathBuf::from(home).join(".local").join("share"))
            })
            .map(|base| base.join("zeron").join("voice-gemini-key"))
    }
}

fn default_key_file_path() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        key_file_path()
    }
}

fn read_key_file(path: &std::path::Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() >= 12 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    } else {
        "••••".to_owned()
    }
}

pub(crate) fn is_disabled_by_env() -> bool {
    std::env::var("ZERON_VOICE_CLOUD")
        .ok()
        .is_some_and(|flag| matches!(flag.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off"))
}

pub fn is_configured() -> bool {
    !is_disabled_by_env() && resolve_api_key().is_some()
}

pub fn cloud_key_status() -> CloudKeyStatus {
    let file_path = default_key_file_path();
    let saved_in_file = file_path.as_deref().and_then(read_key_file).is_some();
    if is_disabled_by_env() {
        return CloudKeyStatus {
            configured: false,
            source: "none",
            hint: None,
            saved_in_file,
        };
    }
    match resolve_api_key_with_file(file_path.as_deref()) {
        Some((key, source)) => CloudKeyStatus {
            configured: true,
            source,
            hint: Some(mask_key(&key)),
            saved_in_file,
        },
        None => CloudKeyStatus {
            configured: false,
            source: "none",
            hint: None,
            saved_in_file,
        },
    }
}

fn save_api_key_at(path: &std::path::Path, raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return clear_api_key_at(path);
    }
    if trimmed.chars().any(char::is_control) {
        anyhow::bail!("Gemini API key must not contain control characters or newlines");
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Could not create {}", parent.display()))?;
    }
    std::fs::write(path, trimmed)
        .with_context(|| format!("Could not write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn clear_api_key_at(path: &std::path::Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("Could not remove {}", path.display())),
    }
}

pub fn save_api_key(key: &str) -> Result<CloudKeyStatus> {
    let path = key_file_path().context("Could not resolve Zeron data folder")?;
    save_api_key_at(&path, key)?;
    Ok(cloud_key_status())
}

pub fn clear_api_key() -> Result<CloudKeyStatus> {
    let path = key_file_path().context("Could not resolve Zeron data folder")?;
    clear_api_key_at(&path)?;
    Ok(cloud_key_status())
}
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_OUTPUT_TOKENS: u32 = 1024;

const DICTATION_PROMPT: &str = "\
Transcribe the spoken audio accurately as clean user dictation text for a coding assistant. \
Preserve the spoken language (Vietnamese, English, or Vietnamese mixed with English technical terms \
such as Zeron, Antigravity, CLIProxyAPI, OMP, DSH, Claude, Gemini, Codex, git, rebase, commit, PR, \
API, MCP, VPS, SQLite, PostgreSQL, Rust, Python, TypeScript, sync, session, deploy, build, config, \
proxy, token, model, prompt). \
Naturally remove minor stutters and filler sounds without translating, summarizing, or adding commentary. \
Output ONLY the transcribed text. If there is no human speech, output an empty string.";

#[derive(Debug, Clone)]
pub(crate) struct GeminiClient {
    api_key: String,
    primary_model: String,
    fallback_model: Option<String>,
    base_url: String,
}

impl GeminiClient {
    pub(crate) fn new(
        api_key: String,
        primary_model: String,
        fallback_model: Option<String>,
        base_url: String,
    ) -> Self {
        Self {
            api_key,
            primary_model,
            fallback_model,
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    pub(crate) fn for_model(primary_model: &str, fallback_model: Option<&str>) -> Result<Self> {
        if is_disabled_by_env() {
            anyhow::bail!("Cloud dictation is disabled (ZERON_VOICE_CLOUD=0)");
        }
        let api_key = resolve_api_key().context(
            "Gemini API key not configured (set GEMINI_API_KEY or %LOCALAPPDATA%\\Zeron\\voice-gemini-key)",
        )?;
        let fallback = fallback_model
            .filter(|f| *f != primary_model)
            .map(str::to_owned);
        let base_url = non_empty_env("ZERON_VOICE_GEMINI_BASE_URL")
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        Ok(Self::new(
            api_key,
            primary_model.to_owned(),
            fallback,
            base_url,
        ))
    }

    pub(crate) fn transcribe_until(
        &self,
        pcm_16khz: &[f32],
        cancel: &transcribe_cpp::CancelToken,
    ) -> Result<String> {
        if cancel.is_cancelled() {
            return Ok(String::new());
        }
        let wav = encode_wav_16khz_mono(pcm_16khz);
        let wav_b64 = base64_encode(&wav);
        let runtime = shared_runtime()?;
        let client = shared_http_client()?;

        runtime.block_on(async {
            match self.call_model(client, &self.primary_model, &wav_b64, cancel).await {
                Ok(text) => Ok(text),
                Err(CallError::Cancelled) => Ok(String::new()),
                Err(CallError::Retryable(err)) => {
                    if cancel.is_cancelled() {
                        return Ok(String::new());
                    }
                    let Some(fallback) = self.fallback_model.as_deref() else {
                        return Err(self.redact_error(err));
                    };
                    match self.call_model(client, fallback, &wav_b64, cancel).await {
                        Ok(text) => Ok(text),
                        Err(CallError::Cancelled) => Ok(String::new()),
                        Err(CallError::Retryable(fb_err) | CallError::Fatal(fb_err)) => {
                            Err(self.redact_error(fb_err))
                        }
                    }
                }
                Err(CallError::Fatal(err)) => Err(self.redact_error(err)),
            }
        })
    }

    async fn call_model(
        &self,
        client: &reqwest::Client,
        model: &str,
        wav_b64: &str,
        cancel: &transcribe_cpp::CancelToken,
    ) -> std::result::Result<String, CallError> {
        let url = format!("{}/models/{model}:generateContent", self.base_url);
        let body = build_request_body(model, wav_b64);

        let send_fut = client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&body)
            .send();

        let response = tokio::select! {
            _ = wait_cancelled(cancel) => return Err(CallError::Cancelled),
            res = tokio::time::timeout(REQUEST_TIMEOUT, send_fut) => {
                match res {
                    Ok(Ok(resp)) => resp,
                    Ok(Err(err)) => {
                        return Err(CallError::Retryable(anyhow::anyhow!(
                            "Gemini STT request failed for {model}: {err}"
                        )));
                    }
                    Err(_) => {
                        return Err(CallError::Retryable(anyhow::anyhow!(
                            "Gemini STT request timed out for {model}"
                        )));
                    }
                }
            }
        };

        let status = response.status();
        if !status.is_success() {
            let err_text = tokio::select! {
                _ = wait_cancelled(cancel) => return Err(CallError::Cancelled),
                res = tokio::time::timeout(REQUEST_TIMEOUT, response.text()) => {
                    res.ok().and_then(Result::ok).unwrap_or_default()
                }
            };
            let detail = err_text.trim();
            let msg = if detail.is_empty() {
                format!("Gemini STT HTTP {} for {model}", status.as_u16())
            } else {
                let snippet: String = detail.chars().take(240).collect();
                format!("Gemini STT HTTP {} for {model}: {snippet}", status.as_u16())
            };
            return if is_retryable_status(status) {
                Err(CallError::Retryable(anyhow::anyhow!(msg)))
            } else {
                Err(CallError::Fatal(anyhow::anyhow!(msg)))
            };
        }

        let payload: Value = tokio::select! {
            _ = wait_cancelled(cancel) => return Err(CallError::Cancelled),
            res = tokio::time::timeout(REQUEST_TIMEOUT, response.json::<Value>()) => {
                match res {
                    Ok(Ok(v)) => v,
                    Ok(Err(err)) => {
                        return Err(CallError::Retryable(anyhow::anyhow!(
                            "Gemini STT returned invalid JSON for {model}: {err}"
                        )));
                    }
                    Err(_) => {
                        return Err(CallError::Retryable(anyhow::anyhow!(
                            "Gemini STT response timed out for {model}"
                        )));
                    }
                }
            }
        };

        Ok(extract_transcript(&payload))
    }

    fn redact_error(&self, err: anyhow::Error) -> anyhow::Error {
        let msg = err.to_string();
        if !self.api_key.is_empty() && msg.contains(&self.api_key) {
            anyhow::anyhow!("{}", msg.replace(&self.api_key, "[REDACTED]"))
        } else {
            err
        }
    }
}

enum CallError {
    Cancelled,
    Retryable(anyhow::Error),
    Fatal(anyhow::Error),
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn resolve_api_key_with_file(
    path: Option<&std::path::Path>,
) -> Option<(String, &'static str)> {
    if let Some(k) = non_empty_env("ZERON_VOICE_GEMINI_KEY") {
        return Some((k, "env"));
    }
    if let Some(k) = path.and_then(read_key_file) {
        return Some((k, "file"));
    }
    if let Some(k) = non_empty_env("GEMINI_API_KEY") {
        return Some((k, "env"));
    }
    None
}

fn resolve_api_key() -> Option<String> {
    let path = default_key_file_path();
    resolve_api_key_with_file(path.as_deref()).map(|(k, _)| k)
}

fn shared_runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    if let Some(rt) = RT.get() {
        return Ok(rt);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("zeron-voice-cloud")
        .enable_all()
        .build()
        .context("Could not initialize voice cloud runtime")?;
    let _ = RT.set(rt);
    Ok(RT.get().expect("initialized runtime"))
}

fn shared_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .pool_idle_timeout(POOL_IDLE_TIMEOUT)
        .build()
        .context("Could not initialize voice HTTP client")?;
    let _ = CLIENT.set(client);
    Ok(CLIENT.get().expect("initialized HTTP client"))
}

async fn wait_cancelled(cancel: &transcribe_cpp::CancelToken) {
    while !cancel.is_cancelled() {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status.as_u16(),
        404 | 429 | 500 | 502 | 503 | 504
    )
}

fn uses_thinking_budget_zero(model: &str) -> bool {
    model.contains("2.5") || model.contains("3.1")
}

fn build_request_body(model: &str, wav_b64: &str) -> Value {
    let mut gen_cfg = serde_json::Map::new();
    gen_cfg.insert("temperature".to_owned(), json!(0.0));
    gen_cfg.insert("maxOutputTokens".to_owned(), json!(MAX_OUTPUT_TOKENS));
    if uses_thinking_budget_zero(model) {
        gen_cfg.insert("thinkingConfig".to_owned(), json!({ "thinkingBudget": 0 }));
    }
    json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": DICTATION_PROMPT },
                { "inlineData": { "mimeType": "audio/wav", "data": wav_b64 } }
            ]
        }],
        "generationConfig": Value::Object(gen_cfg),
    })
}

fn extract_transcript(body: &Value) -> String {
    let mut out = String::new();
    if let Some(parts) = body
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
    {
        for part in parts {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                out.push_str(text);
            }
        }
    }
    let trimmed = out.trim();
    if is_noise_only(trimmed) {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

fn is_noise_only(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "" | "<noise>" | "[noise]" | "[silence]" | "[inaudible]" | "(silence)" | "(no speech)" | "empty"
    )
}

fn encode_wav_16khz_mono(samples: &[f32]) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 16_000;
    const CHANNELS: u16 = 1;
    const BITS_PER_SAMPLE: u16 = 16;
    let data_bytes = (samples.len() as u32).saturating_mul(2);
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);

    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&36u32.saturating_add(data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&CHANNELS.to_le_bytes());
    buf.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());

    for &s in samples {
        let clamped = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        let q = (clamped * 32767.0).round() as i16;
        buf.extend_from_slice(&q.to_le_bytes());
    }
    buf
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut chunks = bytes.chunks_exact(3);
    for c in &mut chunks {
        let n = (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match chunks.remainder() {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn base64_and_wav_header_are_valid() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");

        let wav = encode_wav_16khz_mono(&[0.0, 0.5, -1.0, 2.0, f32::NAN]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 10);
        assert_eq!(wav.len(), 54);
        assert_eq!(i16::from_le_bytes(wav[44..46].try_into().unwrap()), 0);
        assert_eq!(i16::from_le_bytes(wav[48..50].try_into().unwrap()), -32767);
        assert_eq!(i16::from_le_bytes(wav[50..52].try_into().unwrap()), 32767);
        assert_eq!(i16::from_le_bytes(wav[52..54].try_into().unwrap()), 0);
    }

    #[test]
    fn extract_transcript_skips_thoughts_and_noise_markers() {
        let with_thought = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "thought": true, "text": "internal chain" },
                        { "text": "  sync với session " },
                        { "text": "Zeron đi  " }
                    ]
                }
            }]
        });
        assert_eq!(extract_transcript(&with_thought), "sync với session Zeron đi");

        for marker in ["<noise>", "[Silence]", "(no speech)", "EMPTY", "   "] {
            let body = json!({
                "candidates": [{ "content": { "parts": [{ "text": marker }] } }]
            });
            assert_eq!(extract_transcript(&body), "", "marker={marker}");
        }
    }

    #[test]
    fn thinking_config_matches_model_generation() {
        let b31 = build_request_body("gemini-3.1-flash-lite", "AAAA");
        assert_eq!(b31["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0);
        let b25 = build_request_body("gemini-2.5-flash", "AAAA");
        assert_eq!(b25["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0);
        let b35 = build_request_body("gemini-3.5-flash-lite", "AAAA");
        assert!(b35["generationConfig"].get("thinkingConfig").is_none());
    }

    #[test]
    fn mock_gemini_transcribe_header_utf8_and_503_fallback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let secret = "test-secret-key-xyz";

        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for i in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let content_len = headers
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let n = stream.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let req_line = headers.lines().next().unwrap_or("").to_owned();
                let has_key_header = headers.lines().any(|l| {
                    l.split_once(':').is_some_and(|(k, v)| {
                        k.eq_ignore_ascii_case("x-goog-api-key") && v.trim() == secret
                    })
                });
                assert!(!req_line.contains(secret), "API key must never be in URL");
                assert!(has_key_header, "missing x-goog-api-key header");
                seen.push(req_line);

                let (status, resp_body) = if i == 0 {
                    (
                        "503 Service Unavailable",
                        r#"{"error":{"code":503,"message":"overloaded"}}"#.to_owned(),
                    )
                } else {
                    (
                        "200 OK",
                        json!({
                            "candidates": [{
                                "content": {
                                    "parts": [{ "text": "check lại CLIProxyAPI và rebase nhánh main" }]
                                }
                            }]
                        })
                        .to_string(),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
            seen
        });

        let client = GeminiClient::new(
            secret.to_owned(),
            "gemini-3.1-flash-lite".to_owned(),
            Some("gemini-3.5-flash-lite".to_owned()),
            format!("http://{addr}"),
        );
        let cancel = transcribe_cpp::CancelToken::new();
        let text = client.transcribe_until(&vec![0.1f32; 4000], &cancel).unwrap();
        let seen = server.join().unwrap();

        assert_eq!(text, "check lại CLIProxyAPI và rebase nhánh main");
        assert!(seen[0].contains("/models/gemini-3.1-flash-lite:generateContent"));
        assert!(seen[1].contains("/models/gemini-3.5-flash-lite:generateContent"));
    }

    #[test]
    fn key_helpers_mask_save_clear_and_reject_control_chars() {
        assert_eq!(mask_key("AIzaSy1234567890abcd"), "AIza…abcd");
        assert_eq!(mask_key("shortkey"), "••••");

        let dir = std::env::temp_dir().join(format!("zeron-voice-key-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested").join("voice-gemini-key");

        assert!(save_api_key_at(&path, "abc\ndef").is_err());
        assert!(!path.exists());

        save_api_key_at(&path, "  AQ.testkey1234567890  ").unwrap();
        assert_eq!(read_key_file(&path).as_deref(), Some("AQ.testkey1234567890"));

        let resolved = resolve_api_key_with_file(Some(&path));
        assert!(resolved.is_some());
        if non_empty_env("ZERON_VOICE_GEMINI_KEY").is_none() {
            assert_eq!(
                resolved,
                Some(("AQ.testkey1234567890".to_owned(), "file"))
            );
        }

        save_api_key_at(&path, "   ").unwrap();
        assert!(!path.exists());
        clear_api_key_at(&path).unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "calls live Gemini API"]
    fn live_gemini_transcribe_testdata_wav() {
        let key = non_empty_env("ZERON_VOICE_GEMINI_KEY")
            .or_else(|| non_empty_env("GEMINI_API_KEY"))
            .or_else(|| {
                let local = std::env::var_os("LOCALAPPDATA")?;
                let raw = std::fs::read_to_string(
                    std::path::PathBuf::from(local).join("Zeron").join("voice-gemini-key"),
                )
                .ok()?;
                let t = raw.trim();
                (!t.is_empty()).then(|| t.to_owned())
            })
            .expect("GEMINI_API_KEY or %LOCALAPPDATA%\\Zeron\\voice-gemini-key required");

        let reader = hound::WavReader::new(&include_bytes!("../testdata/en-fleurs-1548.wav")[..])
            .unwrap();
        let rate = reader.spec().sample_rate;
        let samples: Vec<f32> = reader
            .into_samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect();
        let pcm = crate::resample::for_model(samples, rate).unwrap();

        let client = GeminiClient::new(
            key,
            CLOUD_MODELS[0].id.to_owned(),
            Some(CLOUD_MODELS[0].fallback_id.to_owned()),
            DEFAULT_BASE_URL.to_owned(),
        );
        let cancel = transcribe_cpp::CancelToken::new();
        let started = std::time::Instant::now();
        let text = client.transcribe_until(&pcm, &cancel).unwrap();
        println!("live Gemini STT elapsed={:?} text={text:?}", started.elapsed());
        assert!(
            text.to_ascii_lowercase().contains("satellite"),
            "unexpected transcript: {text:?}"
        );
    }
}
