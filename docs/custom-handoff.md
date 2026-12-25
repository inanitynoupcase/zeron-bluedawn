# Zeron Custom Build — Handoff & Khác biệt so với bản gốc

## 1. Thông tin bản build hiện tại

- **Upstream base:** `zeronsh/zeron` `v0.3.39` (`1b961e63`)
- **Public repo:** `inanitynoupcase/zeron-bluedawn` (`main`)
- **Distribution & auto-update feed:** `https://zeron.bluedawn.cloud` (`/win`, `/mac`, `/install.ps1`, `/install.sh`)
- **Signing:** Ed25519 manifest signature (`ssh-keygen -Y verify`) + mandatory SHA-256 on all platforms (unsigned Windows / ad-hoc macOS binaries)

---

## 2. Bản custom khác gì so với bản gốc Zeron `0.3.39`

Toàn bộ 25 commit custom trên `origin/main` chia thành 9 nhóm:

### 1) Edit Prompt / Rewind + Selective Code Revert
Commits: `08c63143`, `4ba30a53`, `03d263ac`
- Hover tin nhắn user hiện nút `Edit` / `Rewind`; bấm `Esc` 2 lần mở prompt picker để chọn turn cần quay lại.
- Cắt transcript in-place tại host và ghi marker `[Conversation rewound]`; `ProviderGate` replay sạch lịch sử sau rewind để model không giữ ngữ cảnh cũ (dung sai lệch đồng hồ cross-device `5s`).
- Chụp snapshot stat-manifest + SHA-256 CAS trước mỗi turn (kể cả đường steer); modal chọn tick từng file cần khôi phục và banner `Undo` hoàn tác nếu cần.
- Chặn false-positive `Delete`/`Recreate` khi scan thư mục lớn bị cắt ngắn (partial scan).
- Đấu nối đầy đủ cho cả composer mặc định lẫn template `zeron-v2`.

### 2) Smart File Preview, Cross-Device File Search & Sửa/Lưu trực tiếp
Commits: `842e6d7a`, `26bcaac6`, `1dd35217`, `095360b7`, `25870d56`, `b36f0e24`
- Click đường dẫn Windows, inline code, link markdown hoặc ảnh ngoài workspace mở thẳng trong right preview pane (breadcrumb và menu reveal đúng đường dẫn).
- Tự tìm fallback theo basename/suffix trên cùng máy khi đường dẫn tương đối hoặc lệch thư mục; phân biệt rõ trạng thái `missing` và `gone`.
- Tìm và preview file read-only từ máy khác thông qua `peer-search-roots.json` + RPC `FindPeerFile` (mở tab `peer-root:` mang đủ ngữ cảnh thiết bị nguồn).
- Cho phép chỉnh sửa và lưu atomic ngay trên file viewer, bao gồm file ngoài workspace nằm trong allowlist an toàn.

### 3) Local HTML Preview (WebView2 Loopback HTTP + `.otf` Font MIME)
Commits: `e9d1567a`, `15617fa3`
- Phục vụ preview `.html` local qua loopback HTTP server scoped trong `apps/zgx` thay vì `file:///` thuần.
- Tải được asset thư mục cha (`../fonts/*.otf`, `../assets/*`), chạy `document.fonts.load` và `<canvas>` không dính lỗi CORS.
- Bổ sung MIME `font/otf` cùng các định dạng font/media phổ biến (`woff2`, `woff`, `ttf`, `svg`, `webp`).

### 4) Chrome-style Multi-Session Tabs & Cuộn ngang bằng con lăn chuột
Commits: `454b2a17`, `5a81566f`
- Thanh tab đa phiên kiểu Chrome để chuyển nhanh qua lại giữa các session đang mở.
- Lăn chuột dọc trên thanh tab tự cuộn ngang khi danh sách tab dài vượt khung cửa sổ.

### 5) Cloud Voice Dictation (Gemini AI Studio)
Commits: `50d33f75`, `e44e0fa9`, `8ef4d7d2`
- Backend cloud STT dùng `gemini-3.1-flash-lite` qua Gemini AI Studio (0 RAM/GPU local, hiểu ngữ cảnh Việt–Anh).
- Chọn model và nhập API key trực tiếp trong `Settings -> Voice` (lưu local tại `%LOCALAPPDATA%\Zeron\voice-gemini-key`).

### 6) Tải ảnh & đính kèm từ xa mượt hơn
Commits: `f82df309`, `3e284b1b`, `e9d1567a`
- Gỡ giới hạn 32 ảnh markdown trong hàng đợi fetch từ xa.
- Cache đính kèm remote immutable theo đường dẫn.
- Ưu tiên hàng đợi LIFO để ảnh trong session đang mở tải trước.

### 7) Antigravity Clean CLI Multi-Account, Quota Reset Timer & Import Session
Commits: `9d17b0de`, `33f71ba3`, `11b9665e`, `2d8bb8d8`, `8fcafced`, `d3ff6978`, `e9d1567a`
- Loại bỏ toàn bộ lời gọi trực tiếp endpoint nội bộ Google — chỉ dùng `antigravity` CLI thuần với token tách trong temp `HOME/.gemini/antigravity-cli`.
- Chuyển tài khoản toàn cục, giữ nhãn gói plan, giới hạn concurrency lấy quota, tắt console nền & auto-updater, ngừng retry tài khoản không hợp lệ.
- Hiển thị thời gian reset quota (kèm ngày nếu >24h) ngay trong account picker của composer.
- Kèm example `import_agy` để migrate session từ Antigravity Desktop sang Zeron.

### 8) ACP Providers (`dsh` / `omp`) & Windows UX Fixes
Commits: `167defbb`, `26bcaac6`, `842e6d7a`, `2d8bb8d8`, `e9d1567a`
- Flatten `configOptions` theo nhóm cho các ACP agent như `dsh`; sửa hiển thị/đăng nhập provider `omp` và `dsh`.
- Giữ popup trong cửa sổ (`ZGX_POPUP_WINDOWS=0`) tránh trắng màn hình, ẩn console nền Windows.
- Tự phục hồi khi gặp lỗi `seed_chat2` `409` conflict.

### 9) Pipeline Update / Build / Deploy đa máy
Commits: `9d17b0de`, `8ef4d7d2`, cộng thêm `scripts/publish-release.ps1` và `scripts/install-standalone.ps1`
- `scripts/update-custom.ps1`: tự fetch/rebase `origin/main`, chạy test + compliance audit, build release `--locked`, xác thực `package-manifest.json` + `--builtin-plugins-digest`, hỗ trợ `-HotSwap`.
- `.github/workflows/custom-release.yml`: build tự động Windows x64 (`setup.exe` + `.zip`) và macOS Apple Silicon (`.dmg` + `-app.tar.gz`), ký Ed25519 manifest và phát hành lên GitHub Releases.
- `dist/bluedawn/` (`index.html`, `install.ps1`, `install.sh`) + `scripts/sync-vps-feed.ps1`: landing page và auto-update feed qua `https://zeron.bluedawn.cloud` (HTTP `302` redirect sang GitHub Releases CDN).

---

## 3. Cài mới & Cập nhật trên máy riêng KHÔNG dùng Tailscale (Windows x64)

Bản build custom không phụ thuộc Tailscale; đồng bộ session và cross-device file preview đi qua cloud relay của Zeron.

### Cách 1 (khuyên dùng — 0 SmartScreen / 0 Gatekeeper): 1 lệnh từ `zeron.bluedawn.cloud`

- **Windows x64 (PowerShell):**
  ```powershell
  irm https://zeron.bluedawn.cloud/install.ps1 | iex
  ```
- **macOS Apple Silicon (Terminal):**
  ```bash
  curl -fsSL https://zeron.bluedawn.cloud/install.sh | sh
  ```

Cả 2 script tự kiểm tra chữ ký Ed25519 + SHA-256 trước khi giải nén, giữ nguyên 100% dữ liệu Zeron cũ (`%LOCALAPPDATA%\Zeron` / `~/Library/Application Support/Zeron`) và hỗ trợ nâng cấp in-place từ bản gốc `zeron.sh` lẫn bản custom cũ.

### Cách 2: tải trực tiếp từ GitHub Releases (`inanitynoupcase/zeron-bluedawn`)

- Windows: `zeron-<ver>-windows-x86_64-setup.exe` (chưa ký cert → *More info → Run anyway* lần đầu) hoặc `.zip` portable.
- macOS: `zeron-<ver>-macos-arm64.dmg` (kéo vào `Applications` rồi chạy `xattr -dr com.apple.quarantine /Applications/Zeron.app`).

### Dữ liệu theo máy (giữ nguyên khi cập nhật)

Nằm tại `%LOCALAPPDATA%\Zeron\` — không nằm trong gói Release và không bị script ghi đè:
- `voice-gemini-key`: copy tay nếu muốn dùng mic Gemini AI Studio trên máy đó (tuyệt đối không đưa vào Git hoặc GitHub Release).
- `peer-search-roots.json`: danh sách JSON các thư mục cho phép những máy Zeron khác tìm và preview read-only qua cloud relay.

### macOS / Linux

Gói Release đóng sẵn hỗ trợ **Windows x64** và **macOS Apple Silicon (`arm64`, macOS 13+)**. Linux/Intel Mac cần clone `inanitynoupcase/zeron-bluedawn` và build từ source (`cargo build --release --locked`).

---

## 4. Quy trình maintainer khi phát hành bản mới

1. **Rebase & build kiểm tra local:**
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\update-custom.ps1 -HotSwap
   ```
2. **Đẩy nhánh sạch lên `inanitynoupcase/zeron-bluedawn`:**
   ```powershell
   $env:GCM_INTERACTIVE = 'never'
   $env:GIT_TERMINAL_PROMPT = '0'
   git push public HEAD:refs/heads/main
   ```
3. **Chạy workflow GitHub Actions `custom-release.yml`:** build cả Windows x64 lẫn macOS `arm64`, ký Ed25519 manifest và phát hành lên GitHub Releases.
4. **Đồng bộ metadata lên `zeron.bluedawn.cloud`:**
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\sync-vps-feed.ps1 -Tag v<version>
   ```

**Invariants bắt buộc:**
- Không sửa `Cargo.toml`, `Cargo.lock`, `apps/zgx/Cargo.toml`, `apps/zgx/Cargo.lock` (build phải pass `--locked`).
- Không push commit custom lên `origin` (`zeronsh/zeron.git`).
- Không đưa `voice-gemini-key`, API key, token, `.env`, `*.old.*`, private signing key, hoặc tên máy nội bộ vào repo public.

---

## 5. Backlog tùy chọn (chưa làm)
- Tăng timeout `wait_marker` trong `apps/zgx/ui/screens/chat/rewind.luau` từ `800ms` lên `3000ms` để tránh hụt relay cross-device khi edit prompt từ máy phụ.
- Tự retry 1 lần cho các read-only forwarded RPC trong `crates/engine/src/rpc.rs` khi gặp reset kết nối tạm thời (`os error 10054`).
- Thêm standalone sidebar `Fork` / `Fork from here` tại tin nhắn bất kỳ (bản gốc hiện mới có `ForkSideChat`).
