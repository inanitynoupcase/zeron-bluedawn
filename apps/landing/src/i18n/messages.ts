export type Locale = "en" | "vi" | "zh";

export const LOCALES: readonly Locale[] = ["en", "vi", "zh"] as const;

export interface LocaleMeta {
  code: Locale;
  htmlLang: string;
  label: string;
  nativeName: string;
  path: string;
}

export const LOCALE_META: Record<Locale, LocaleMeta> = {
  en: { code: "en", htmlLang: "en", label: "EN", nativeName: "English", path: "/" },
  vi: { code: "vi", htmlLang: "vi", label: "VI", nativeName: "Tiếng Việt", path: "/vi" },
  zh: { code: "zh", htmlLang: "zh-Hans", label: "中文", nativeName: "简体中文", path: "/zh" },
};

export function isLocale(value: unknown): value is Locale {
  return value === "en" || value === "vi" || value === "zh";
}

export function localePath(locale: Locale): string {
  return LOCALE_META[locale].path;
}

export function htmlLang(locale: Locale): string {
  return LOCALE_META[locale].htmlLang;
}

export function detectBrowserLocale(languages?: readonly string[]): Locale {
  if (!languages) return "en";
  for (const raw of languages) {
    const code = raw.toLowerCase();
    if (code === "vi" || code.startsWith("vi-")) return "vi";
    if (code === "zh" || code.startsWith("zh-")) return "zh";
    if (code === "en" || code.startsWith("en-")) return "en";
  }
  return "en";
}

export function resolveInitialLocale(opts: {
  pathname: string;
  search?: string;
  stored?: string | null;
  languages?: readonly string[];
}): Locale {
  const path = opts.pathname.replace(/\/+$/, "") || "/";
  if (path === "/vi" || path === "/vi.html") return "vi";
  if (path === "/zh" || path === "/zh.html") return "zh";
  if (opts.search) {
    const langParam = new URLSearchParams(opts.search).get("lang")?.toLowerCase();
    if (isLocale(langParam)) return langParam;
  }
  if (isLocale(opts.stored)) return opts.stored;
  return detectBrowserLocale(opts.languages);
}

export interface ChangeRow {
  area: string;
  detail: string;
  scope: string;
}

export interface BuildCopy {
  detail: string;
  label: string;
  hint: string;
}

export interface Messages {
  site: {
    title: string;
    description: string;
  };
  nav: {
    homeAria: string;
    linksAria: string;
    langAria: string;
    changes: string;
    download: string;
  };
  hero: {
    title: string;
    leadBeforeBase: string;
    leadAfterBase: string;
    github: string;
  };
  agents: {
    statementLead: string;
    statementRest: string;
    trackTitle: string;
    trackBody: string;
    worksTitle: string;
    worksBody: string;
  };
  changes: {
    statementLeadBeforeBase: string;
    statementLeadAfterBase: string;
    statementRest: string;
    rows: readonly ChangeRow[];
  };
  review: {
    statementLead: string;
    statementRest: string;
    diffTitle: string;
    diffBody: string;
    chartsTitle: string;
    chartsBody: string;
  };
  yours: {
    statementLead: string;
    statementRest: string;
    pickTitle: string;
    pickBody: string;
    themeAria: string;
    pluginsTitle: string;
    pluginsBody: string;
    vscodeTitle: string;
    vscodeBody: string;
    scenesTitle: string;
    scenesBody: string;
  };
  machines: {
    statementLead: string;
    statementRest: string;
    whereTitle: string;
    whereBody: string;
    phoneTitle: string;
    phoneBody: string;
    localTitle: string;
    localBody: string;
    serverTitle: string;
    serverBody: string;
    cloudTitle: string;
    cloudBody: string;
  };
  downloads: {
    statementLead: string;
    statementRest: string;
    versionBefore: string;
    versionMid: string;
    versionAfter: string;
    allReleases: string;
    quickInstall: string;
    winCmdLabel: string;
    macCmdLabel: string;
    quickHint: string;
    directFiles: string;
    downloadBtn: string;
    builds: {
      macos: BuildCopy;
      "macos-tar": BuildCopy;
      windows: BuildCopy;
      "windows-portable": BuildCopy;
    };
    scenarios: string;
    freshTitle: string;
    freshBodyHtml: string;
    existingTitle: string;
    existingBodyHtml: string;
    revertTitle: string;
    revertBodyHtml: string;
    signing: string;
    signingBodyHtml: string;
    fpLabel: string;
    checksumFallbackHtml: string;
    releaseNotes: string;
  };
  copy: {
    idle: string;
    copied: string;
    ariaLabel: string;
  };
  footer: {
    about: string;
    colBuild: string;
    colSource: string;
    colUpstream: string;
    releases: string;
    license: string;
    baseLeft: string;
    baseRight: string;
  };
  notFound: {
    pageTitle: string;
    title: string;
    lead: string;
    back: string;
  };
}

export const MESSAGES: Record<Locale, Messages> = {
  en: {
    site: {
      title: "Zeron+: custom desktop build of Zeron",
      description:
        "Zeron+ builds on upstream Zeron v0.3.39 for Windows x64 and macOS Apple Silicon with prompt rewind, file editing, loopback HTML preview, Chrome-style tabs, CLI-only Antigravity accounts, and Ed25519-signed updates.",
    },
    nav: {
      homeAria: "Zeron+ home",
      linksAria: "Zeron+ links",
      langAria: "Language",
      changes: "Changes",
      download: "Download",
    },
    hero: {
      title: "Zeron+, built for daily desktop work",
      leadBeforeBase: "A public fork of Zeron ",
      leadAfterBase:
        " for Windows x64 and macOS Apple Silicon. Adds prompt rewind with file revert, in-pane file editing, loopback HTML preview, Chrome-style tabs, CLI-only Antigravity accounts, and Ed25519-signed updates.",
      github: "View source on GitHub",
    },
    agents: {
      statementLead: "Every agent you run, in one window.",
      statementRest:
        "Zeron works with the coding agents you already use and puts their sessions side by side.",
      trackTitle: "Keep track of every session",
      trackBody:
        "See which agents have finished, which are still working and which need an answer from you, across all your projects.",
      worksTitle: "Works with the agents you already use",
      worksBody:
        "Zeron runs each agent with the account and configuration it already has on your machine.",
    },
    changes: {
      statementLeadBeforeBase: "What Zeron+ adds over upstream ",
      statementLeadAfterBase: ".",
      statementRest: "Same core, same data directory, unmodified Cargo.toml and Cargo.lock.",
      rows: [
        {
          area: "Rewind & revert",
          detail:
            "Hover any sent prompt to edit or rewind, or press Esc twice to open the picker. Truncates transcript at the host with ProviderGate replay and stores SHA-256 CAS snapshots so you can tick which changed files to revert (with Undo).",
          scope: "Win + Mac",
        },
        {
          area: "Files & preview",
          detail:
            "Click Windows paths, inline code, or outside-workspace images to open them in the right preview pane. Edit and save atomically in place, download a copy of text or binary files (Save Copy As), and search read-only files on other devices via peer-search-roots.json.",
          scope: "Win + Mac",
        },
        {
          area: "HTML preview",
          detail:
            "Serves local .html previews over scoped loopback HTTP inside WebView2 so parent-relative assets (../fonts/*.otf, ../assets/*) load without file:// CORS errors, with font/otf MIME support.",
          scope: "Win + Mac",
        },
        {
          area: "Session tabs",
          detail:
            "Chrome-style multi-session tab strip. Vertical mouse-wheel input scrolls long tab bars horizontally, and Ctrl+Tab cycles open tabs instead of sidebar sessions.",
          scope: "Win + Mac",
        },
        {
          area: "Antigravity & ACP",
          detail:
            "CLI-only multi-account switching with isolated temp HOME tokens, quota reset timers with dates when reset is over 24 hours away, and flattened grouped configOptions for ACP agents.",
          scope: "Win + Mac",
        },
        {
          area: "Voice",
          detail:
            "Optional Gemini AI Studio cloud dictation backend (gemini-3.1-flash-lite) in Settings -> Voice. API keys stay local on your machine.",
          scope: "Win + Mac",
        },
        {
          area: "Updater",
          detail:
            "Fail-closed custom feed that never falls back to edge.zeron.sh or latest.txt, verifies Ed25519 manifest signatures via ssh-keygen -Y verify, requires 64-hex SHA-256 on both OSes, and blocks restart while sessions are still running.",
          scope: "Win + Mac",
        },
        {
          area: "Windows UX",
          detail:
            "In-window popups (ZGX_POPUP_WINDOWS=0) to avoid blank white frames, hidden background console spawns, explicit file/image read timeouts, and WouldBlock write buffering on RPC.",
          scope: "Windows",
        },
      ],
    },
    review: {
      statementLead: "Review the work without leaving the conversation.",
      statementRest:
        "See what an agent changed and what it found, and commit from the same window.",
      diffTitle: "Review changes as they are made",
      diffBody:
        "Read the diff of every file an agent touches, stage the changes you want and commit them from the session.",
      chartsTitle: "Get answers as charts and tables",
      chartsBody:
        "Agents can reply with charts, tables and diagrams, which Zeron draws natively in your theme.",
    },
    yours: {
      statementLead: "Make it your own.",
      statementRest: "Change how Zeron looks with themes, and what it can do with plugins.",
      pickTitle: "Pick a theme",
      pickBody:
        "Zeron comes with themes for light and dark, and its window is frosted glass, so your desktop shows through it.",
      themeAria: "Theme",
      pluginsTitle: "Plugins",
      pluginsBody:
        "Add panels, commands and status lines to Zeron, or ask an agent to write a plugin for you.",
      vscodeTitle: "VS Code themes",
      vscodeBody: "Import any VS Code theme, including its syntax and terminal colours.",
      scenesTitle: "Scenes",
      scenesBody: "Put artwork behind new chats that moves with your pointer.",
    },
    machines: {
      statementLead: "Run agents on any of your machines.",
      statementRest:
        "Start a session on your laptop, on a server or in the cloud, and follow it from every device you own.",
      whereTitle: "Choose where each session runs",
      whereBody:
        "Start a session on this computer, on a server you have set up, or on a Zeron Cloud machine created for it.",
      phoneTitle: "Follow along from your phone",
      phoneBody:
        "Open any running session on iOS or Android to read its progress, answer its questions and send new instructions.",
      localTitle: "Local by default",
      localBody:
        "Zeron needs no account and no network connection. Your sessions stay on your computer unless you turn on sync.",
      serverTitle: "Runs on a server",
      serverBody:
        "Install the headless engine on a Linux server to keep agents running after you close your laptop.",
      cloudTitle: "Zeron Cloud",
      cloudBody: "Give a session its own hosted machine, which sleeps while the session is idle.",
    },
    downloads: {
      statementLead: "Download Zeron+.",
      statementRest: "Free, open source builds for Windows x64 and macOS Apple Silicon.",
      versionBefore: "Latest release is ",
      versionMid: " (base ",
      versionAfter: ").",
      allReleases: "All releases",
      quickInstall: "Quick install",
      winCmdLabel: "Windows x64 (PowerShell, no admin needed)",
      macCmdLabel: "macOS 13+ Apple Silicon (Terminal)",
      quickHint:
        "Recommended: downloads over HTTPS without browser quarantine flags, verifies the Ed25519 manifest signature and SHA-256 checksum, and keeps existing sessions and settings intact.",
      directFiles: "Direct files",
      downloadBtn: "Download",
      builds: {
        macos: {
          detail: "Apple silicon · dmg",
          label: "Download for macOS",
          hint: "Apple silicon · DMG",
        },
        "macos-tar": {
          detail: "Apple silicon · app.tar.gz",
          label: "Download for macOS",
          hint: "Apple silicon · App tarball",
        },
        windows: {
          detail: "x64 · installer",
          label: "Download for Windows",
          hint: "Windows x64 · Installer",
        },
        "windows-portable": {
          detail: "x64 · portable zip",
          label: "Download for Windows",
          hint: "Windows x64 · Portable ZIP",
        },
      },
      scenarios: "Scenarios",
      freshTitle: "Fresh install.",
      freshBodyHtml:
        'Windows installs per-user to <code>%LOCALAPPDATA%\\Programs\\Zeron</code> with Start Menu shortcut and <code>zeron://</code> handler. macOS installs to <code>/Applications/Zeron.app</code> (falling back to <code>~/Applications</code> if needed). Linux and Intel Mac users can build from source with <code>cargo build --release --locked</code>.',
      existingTitle: "Already on stock zeron.sh or an older custom build.",
      existingBodyHtml:
        "Keeps the same Windows AppId so it updates in place without duplicate installs or database conflicts. On Windows, if Zeron is open, <code>install.ps1</code> hot-swaps files without killing active sessions and asks you to restart when idle. Existing Beta channel selections still resolve via <code>/beta/manifest.json</code>. All user data stays in <code>%LOCALAPPDATA%\\Zeron</code> or <code>~/Library/Application Support/Zeron</code>.",
      revertTitle: "Return to stock Zeron.",
      revertBodyHtml:
        'Download the official installer from <a class="inline-link" href="https://zeron.sh">zeron.sh</a> and install over the existing app. Your sessions, accounts, MCP servers, and settings remain untouched.',
      signing: "Signing & checksums",
      signingBodyHtml:
        "No commercial code-signing cert is used (Windows is unsigned, macOS is ad-hoc signed). For manual downloads: on Windows click <em>More info</em>, then <em>Run anyway</em> once; subsequent in-app updates do not trigger SmartScreen. On macOS, drag <code>Zeron.app</code> to Applications and run <code>xattr -dr com.apple.quarantine /Applications/Zeron.app</code>. macOS may prompt again for Microphone or Keychain access after ad-hoc updates.",
      fpLabel: "Ed25519 fingerprint:",
      checksumFallbackHtml:
        'Live SHA-256 checksums load from <code>/release-info.json</code> or see <a class="inline-link" href="https://github.com/inanitynoupcase/zeron-plus/releases/latest" data-release-notes>GitHub Releases</a>.',
      releaseNotes: "Release notes and checksums",
    },
    copy: {
      idle: "Copy",
      copied: "Copied",
      ariaLabel: "Copy the command",
    },
    footer: {
      about: "Custom desktop build of Zeron for Windows x64 and macOS Apple Silicon.",
      colBuild: "Build",
      colSource: "Source",
      colUpstream: "Upstream",
      releases: "Releases",
      license: "MIT License",
      baseLeft: "MIT License. Built on upstream zeronsh/zeron.",
      baseRight: "No commercial code-signing cert. Ed25519 manifest + SHA-256 verification.",
    },
    notFound: {
      pageTitle: "Page not found | Zeron+",
      title: "There is no page here",
      lead: "The link may be old, or the address mistyped.",
      back: "Back to Zeron+",
    },
  },
  vi: {
    site: {
      title: "Zeron+: bản desktop tuỳ biến của Zeron",
      description:
        "Zeron+ phát triển trên nền Zeron v0.3.39 cho Windows x64 và macOS Apple Silicon, thêm tua lại prompt kèm hoàn tác file, sửa file trực tiếp, preview HTML qua loopback, tab kiểu Chrome, tài khoản Antigravity qua CLI và cập nhật ký Ed25519.",
    },
    nav: {
      homeAria: "Trang chủ Zeron+",
      linksAria: "Liên kết Zeron+",
      langAria: "Ngôn ngữ",
      changes: "Thay đổi",
      download: "Tải về",
    },
    hero: {
      title: "Zeron+, tối ưu cho công việc hằng ngày",
      leadBeforeBase: "Bản fork công khai của Zeron ",
      leadAfterBase:
        " cho Windows x64 và macOS Apple Silicon. Bổ sung tua lại prompt kèm hoàn tác file, sửa file ngay trong panel, preview HTML qua loopback, tab kiểu Chrome, tài khoản Antigravity qua CLI và cập nhật ký Ed25519.",
      github: "Xem mã nguồn trên GitHub",
    },
    agents: {
      statementLead: "Mọi agent bạn dùng, trong một cửa sổ.",
      statementRest:
        "Zeron chạy cùng các coding agent sẵn có và đặt mọi session cạnh nhau để dễ theo dõi.",
      trackTitle: "Theo dõi mọi session",
      trackBody:
        "Biết ngay agent nào đã xong, agent nào đang chạy và agent nào cần bạn phản hồi trên toàn bộ dự án.",
      worksTitle: "Dùng ngay agent sẵn trên máy",
      worksBody:
        "Zeron khởi chạy từng agent bằng đúng tài khoản và cấu hình đã thiết lập sẵn trên máy bạn.",
    },
    changes: {
      statementLeadBeforeBase: "Những gì Zeron+ thêm vào so với bản gốc ",
      statementLeadAfterBase: ".",
      statementRest:
        "Giữ nguyên lõi, thư mục dữ liệu, không sửa đổi Cargo.toml và Cargo.lock.",
      rows: [
        {
          area: "Rewind & hoàn tác",
          detail:
            "Rê chuột lên prompt đã gửi để sửa hoặc tua lại, hoặc nhấn Esc hai lần để mở bộ chọn. Cắt transcript phía host với ProviderGate replay và lưu snapshot SHA-256 CAS để bạn chọn từng file cần hoàn tác (có Undo).",
          scope: "Win + Mac",
        },
        {
          area: "File & preview",
          detail:
            "Click đường dẫn Windows, inline code hoặc ảnh ngoài workspace để mở ở panel preview bên phải. Sửa và lưu atomic trực tiếp, tải bản sao file text hoặc binary (Save Copy As), và tìm file chỉ đọc trên máy khác qua peer-search-roots.json.",
          scope: "Win + Mac",
        },
        {
          area: "Preview HTML",
          detail:
            "Phục vụ file .html nội bộ qua loopback HTTP có giới hạn phạm vi trong WebView2 để tài nguyên tương đối (../fonts/*.otf, ../assets/*) tải không bị lỗi CORS file://, kèm MIME font/otf.",
          scope: "Win + Mac",
        },
        {
          area: "Tab session",
          detail:
            "Thanh tab đa session kiểu Chrome. Lăn chuột dọc để cuộn ngang thanh tab dài, và Ctrl+Tab chuyển qua lại giữa các tab đang mở thay vì session ở sidebar.",
          scope: "Win + Mac",
        },
        {
          area: "Antigravity & ACP",
          detail:
            "Đổi nhiều tài khoản chỉ qua CLI với token tách biệt trong temp HOME, bộ đếm reset quota hiện cả ngày khi còn hơn 24 giờ, và làm phẳng configOptions dạng nhóm cho ACP agent.",
          scope: "Win + Mac",
        },
        {
          area: "Giọng nói",
          detail:
            "Tích hợp tuỳ chọn Gemini AI Studio cloud dictation (gemini-3.1-flash-lite) trong Settings -> Voice. API key chỉ lưu cục bộ trên máy bạn.",
          scope: "Win + Mac",
        },
        {
          area: "Trình cập nhật",
          detail:
            "Feed riêng cơ chế fail-closed, không bao giờ quay về edge.zeron.sh hay latest.txt; xác thực chữ ký manifest Ed25519 bằng ssh-keygen -Y verify, bắt buộc SHA-256 đủ 64 ký tự hex trên cả hai OS và chặn restart khi còn session đang chạy.",
          scope: "Win + Mac",
        },
        {
          area: "Trải nghiệm Windows",
          detail:
            "Popup hiển thị trong cửa sổ (ZGX_POPUP_WINDOWS=0) tránh khung trắng, ẩn console nền khi spawn tiến trình, thêm timeout rõ ràng khi đọc file/ảnh và bộ đệm ghi WouldBlock cho RPC.",
          scope: "Windows",
        },
      ],
    },
    review: {
      statementLead: "Xem lại thay đổi ngay trong cuộc hội thoại.",
      statementRest:
        "Kiểm tra agent đã sửa gì, phát hiện những gì và commit luôn từ cùng một cửa sổ.",
      diffTitle: "Soát diff theo thời gian thực",
      diffBody:
        "Đọc diff của từng file agent chạm vào, stage đúng phần bạn muốn và commit trực tiếp trong session.",
      chartsTitle: "Trả lời bằng biểu đồ và bảng",
      chartsBody:
        "Agent có thể trả về biểu đồ, bảng và sơ đồ; Zeron vẽ trực tiếp theo đúng theme của bạn.",
    },
    yours: {
      statementLead: "Tuỳ biến theo cách của bạn.",
      statementRest:
        "Đổi giao diện Zeron bằng theme và mở rộng chức năng với plugin.",
      pickTitle: "Chọn theme",
      pickBody:
        "Zeron có sẵn theme sáng lẫn tối với cửa sổ kính mờ để lộ nền desktop phía sau.",
      themeAria: "Theme",
      pluginsTitle: "Plugin",
      pluginsBody:
        "Thêm panel, lệnh và dòng trạng thái cho Zeron, hoặc nhờ agent tự viết plugin giúp bạn.",
      vscodeTitle: "Theme VS Code",
      vscodeBody: "Nhập bất kỳ theme VS Code nào, gồm cả màu cú pháp và màu terminal.",
      scenesTitle: "Scenes",
      scenesBody: "Đặt hình nền động phía sau khung chat mới, chuyển động theo con trỏ chuột.",
    },
    machines: {
      statementLead: "Chạy agent trên mọi máy bạn có.",
      statementRest:
        "Mở session trên laptop, server hoặc cloud rồi theo dõi từ bất kỳ thiết bị nào.",
      whereTitle: "Chọn nơi chạy từng session",
      whereBody:
        "Khởi chạy session ngay trên máy này, trên server bạn tự dựng, hoặc trên máy Zeron Cloud tạo riêng cho nó.",
      phoneTitle: "Theo dõi từ điện thoại",
      phoneBody:
        "Mở bất kỳ session đang chạy nào trên iOS hoặc Android để xem tiến độ, trả lời câu hỏi và gửi lệnh mới.",
      localTitle: "Mặc định cục bộ",
      localBody:
        "Zeron không đòi tài khoản hay kết nối mạng. Dữ liệu session ở yên trên máy bạn trừ khi bạn bật đồng bộ.",
      serverTitle: "Chạy trên server",
      serverBody:
        "Cài headless engine trên Linux server để agent tiếp tục chạy ngay cả khi bạn gập laptop.",
      cloudTitle: "Zeron Cloud",
      cloudBody:
        "Cấp riêng cho mỗi session một máy hosted, tự ngủ khi session nhàn rỗi.",
    },
    downloads: {
      statementLead: "Tải Zeron+.",
      statementRest: "Bản build mã nguồn mở miễn phí cho Windows x64 và macOS Apple Silicon.",
      versionBefore: "Bản phát hành mới nhất là ",
      versionMid: " (nền ",
      versionAfter: ").",
      allReleases: "Mọi bản phát hành",
      quickInstall: "Cài nhanh",
      winCmdLabel: "Windows x64 (PowerShell, không cần quyền admin)",
      macCmdLabel: "macOS 13+ Apple Silicon (Terminal)",
      quickHint:
        "Khuyên dùng: tải qua HTTPS không bị gắn cờ quarantine của trình duyệt, tự kiểm tra chữ ký Ed25519 cùng SHA-256 và giữ nguyên toàn bộ session, cài đặt hiện có.",
      directFiles: "Tải file trực tiếp",
      downloadBtn: "Tải về",
      builds: {
        macos: {
          detail: "Apple silicon · dmg",
          label: "Tải cho macOS",
          hint: "Apple silicon · DMG",
        },
        "macos-tar": {
          detail: "Apple silicon · app.tar.gz",
          label: "Tải cho macOS",
          hint: "Apple silicon · Gói app tarball",
        },
        windows: {
          detail: "x64 · trình cài đặt",
          label: "Tải cho Windows",
          hint: "Windows x64 · Trình cài đặt",
        },
        "windows-portable": {
          detail: "x64 · bản nén portable",
          label: "Tải cho Windows",
          hint: "Windows x64 · ZIP portable",
        },
      },
      scenarios: "Trường hợp sử dụng",
      freshTitle: "Cài mới.",
      freshBodyHtml:
        'Trên Windows cài theo người dùng tại <code>%LOCALAPPDATA%\\Programs\\Zeron</code> kèm lối tắt Start Menu và giao thức <code>zeron://</code>. Trên macOS cài vào <code>/Applications/Zeron.app</code> (chuyển sang <code>~/Applications</code> nếu cần). Linux và Intel Mac có thể build từ mã nguồn bằng <code>cargo build --release --locked</code>.',
      existingTitle: "Đang dùng zeron.sh gốc hoặc bản custom cũ.",
      existingBodyHtml:
        "Giữ nguyên Windows AppId để nâng cấp tại chỗ, không tạo bản trùng hay xung đột database. Khi Zeron đang mở trên Windows, <code>install.ps1</code> sẽ hot-swap file mà không tắt session đang chạy và nhắc khởi động lại lúc rảnh. Nhánh Beta cũ vẫn tự trỏ qua <code>/beta/manifest.json</code>. Toàn bộ dữ liệu người dùng nằm nguyên tại <code>%LOCALAPPDATA%\\Zeron</code> hoặc <code>~/Library/Application Support/Zeron</code>.",
      revertTitle: "Quay về Zeron gốc.",
      revertBodyHtml:
        'Tải trình cài đặt chính thức từ <a class="inline-link" href="https://zeron.sh">zeron.sh</a> và cài đè lên ứng dụng hiện có. Toàn bộ session, tài khoản, MCP server và cài đặt đều giữ nguyên.',
      signing: "Chữ ký & checksum",
      signingBodyHtml:
        "Không dùng chứng chỉ ký mã thương mại (Windows chưa ký cert, macOS dùng ad-hoc sign). Nếu tải thủ công: trên Windows bấm <em>More info</em> rồi chọn <em>Run anyway</em> một lần; các lần cập nhật trong app về sau không hiện SmartScreen. Trên macOS, kéo <code>Zeron.app</code> vào Applications và chạy <code>xattr -dr com.apple.quarantine /Applications/Zeron.app</code>. macOS có thể hỏi lại quyền Microphone hoặc Keychain sau khi cập nhật ad-hoc.",
      fpLabel: "Dấu vân tay Ed25519:",
      checksumFallbackHtml:
        'Checksum SHA-256 trực tiếp tải từ <code>/release-info.json</code> hoặc xem tại <a class="inline-link" href="https://github.com/inanitynoupcase/zeron-plus/releases/latest" data-release-notes>GitHub Releases</a>.',
      releaseNotes: "Ghi chú phát hành và checksum",
    },
    copy: {
      idle: "Sao chép",
      copied: "Đã chép",
      ariaLabel: "Sao chép lệnh",
    },
    footer: {
      about: "Bản desktop tuỳ biến của Zeron cho Windows x64 và macOS Apple Silicon.",
      colBuild: "Bản build",
      colSource: "Mã nguồn",
      colUpstream: "Bản gốc",
      releases: "Phát hành",
      license: "Giấy phép MIT",
      baseLeft: "Giấy phép MIT. Dựa trên mã nguồn gốc zeronsh/zeron.",
      baseRight: "Không dùng cert thương mại. Xác thực manifest Ed25519 + SHA-256.",
    },
    notFound: {
      pageTitle: "Không tìm thấy trang | Zeron+",
      title: "Trang này không tồn tại",
      lead: "Liên kết có thể đã cũ hoặc địa chỉ bị gõ nhầm.",
      back: "Quay về Zeron+",
    },
  },
  zh: {
    site: {
      title: "Zeron+: Zeron 定制桌面版",
      description:
        "Zeron+ 基于上游 Zeron v0.3.39 构建，支持 Windows x64 与 macOS Apple Silicon，提供提示回退与文件还原、窗格内直接编辑、回环 HTML 预览、Chrome 风格标签页、CLI 独立 Antigravity 账号及 Ed25519 签名更新。",
    },
    nav: {
      homeAria: "Zeron+ 首页",
      linksAria: "Zeron+ 导航",
      langAria: "语言",
      changes: "改动",
      download: "下载",
    },
    hero: {
      title: "Zeron+，为日常桌面开发而定制",
      leadBeforeBase: "基于上游 Zeron ",
      leadAfterBase:
        " 的公开分支，支持 Windows x64 与 macOS Apple Silicon。新增提示回退与文件还原、窗格内编辑文件、回环 HTML 预览、Chrome 风格标签页、CLI 独立 Antigravity 账号以及 Ed25519 签名更新。",
      github: "前往 GitHub 查看源码",
    },
    agents: {
      statementLead: "所有智能体，集中在一个窗口。",
      statementRest: "Zeron 兼容你正在使用的编程智能体，把它们的会话并排放在一起。",
      trackTitle: "掌握每个会话的状态",
      trackBody: "在所有项目中一眼看清哪些智能体已完成、哪些仍在运行、哪些等待你的回复。",
      worksTitle: "直接使用本机现有智能体",
      worksBody: "Zeron 直接沿用各智能体在你电脑上已有的账号与配置来启动会话。",
    },
    changes: {
      statementLeadBeforeBase: "Zeron+ 相比上游 ",
      statementLeadAfterBase: " 新增的内容。",
      statementRest: "保持同一内核与数据目录，不修改 Cargo.toml 和 Cargo.lock。",
      rows: [
        {
          area: "回退与还原",
          detail:
            "悬停已发送的提示即可编辑或回退，也可连按两次 Esc 打开选择器。通过 ProviderGate replay 在主机端截断记录，并以 SHA-256 CAS 快照按文件勾选还原（支持撤销）。",
          scope: "Win + Mac",
        },
        {
          area: "文件与预览",
          detail:
            "点击 Windows 路径、行内代码或工作区外图片即可在右侧预览窗格打开。支持原地原子编辑保存、另存文本或二进制文件副本（Save Copy As），以及通过 peer-search-roots.json 只读搜索其他设备文件。",
          scope: "Win + Mac",
        },
        {
          area: "HTML 预览",
          detail:
            "在 WebView2 中通过受限回环 HTTP 服务加载本地 .html 预览，解决 ../fonts/*.otf 与 ../assets/* 等上级相对资源的 file:// CORS 报错，并补充 font/otf MIME 类型。",
          scope: "Win + Mac",
        },
        {
          area: "会话标签页",
          detail:
            "Chrome 风格多会话标签栏。垂直滚轮可横向滚动超长标签栏，Ctrl+Tab 改为在已打开标签之间切换而非侧边栏会话。",
          scope: "Win + Mac",
        },
        {
          area: "Antigravity 与 ACP",
          detail:
            "纯 CLI 多账号切换与隔离临时 HOME 令牌，额度重置超过 24 小时时显示日期，并将 ACP 智能体的分组 configOptions 扁平化展示。",
          scope: "Win + Mac",
        },
        {
          area: "语音输入",
          detail:
            "在 Settings -> Voice 中提供可选的 Gemini AI Studio 云端听写后端（gemini-3.1-flash-lite）。API 密钥仅保存在本机。",
          scope: "Win + Mac",
        },
        {
          area: "更新器",
          detail:
            "采用 fail-closed 自定义更新源，不再回退到 edge.zeron.sh 或 latest.txt；通过 ssh-keygen -Y verify 校验 Ed25519 清单签名，双平台强制校验 64 位十六进制 SHA-256，并在会话运行时阻止重启。",
          scope: "Win + Mac",
        },
        {
          area: "Windows 体验",
          detail:
            "启用窗内弹窗（ZGX_POPUP_WINDOWS=0）避免白屏，隐藏后台控制台子进程，为文件与图片读取设置显式超时，并为 RPC 增加 WouldBlock 写缓冲。",
          scope: "Windows",
        },
      ],
    },
    review: {
      statementLead: "不用离开对话，即可审查改动。",
      statementRest: "查看智能体修改了什么、发现了什么，并在同一窗口直接提交。",
      diffTitle: "实时查看文件差异",
      diffBody: "阅读智能体修改的每一处差异，暂存需要的改动并在会话内直接提交。",
      chartsTitle: "以图表与表格呈现答案",
      chartsBody: "智能体可返回图表、表格与示意图，Zeron 会按当前主题原生绘制。",
    },
    yours: {
      statementLead: "打造你的专属界面。",
      statementRest: "用主题改变 Zeron 的外观，用插件扩展它的能力。",
      pickTitle: "选择主题",
      pickBody: "Zeron 内置浅色与深色主题，窗口采用磨砂玻璃效果，可透出桌面背景。",
      themeAria: "主题",
      pluginsTitle: "插件",
      pluginsBody: "为 Zeron 添加面板、命令与状态栏，也可以让智能体替你编写插件。",
      vscodeTitle: "VS Code 主题",
      vscodeBody: "可导入任意 VS Code 主题，包括其语法高亮与终端配色。",
      scenesTitle: "场景背景",
      scenesBody: "为新对话窗口加上随指针移动的动态背景图。",
    },
    machines: {
      statementLead: "在你的任意设备上运行智能体。",
      statementRest: "在笔记本、服务器或云端开启会话，并在每台设备上随时跟进。",
      whereTitle: "选择每个会话的运行位置",
      whereBody: "可以在本机、你配置好的服务器，或为会话创建的 Zeron Cloud 主机上启动会话。",
      phoneTitle: "在手机上继续跟进",
      phoneBody: "在 iOS 或 Android 上打开正在运行的会话，查看进度、回复确认并发送新指令。",
      localTitle: "默认本地运行",
      localBody: "Zeron 无需账号和网络连接。除非手动开启同步，否则会话始终留在你的电脑上。",
      serverTitle: "运行在服务器上",
      serverBody: "在 Linux 服务器安装无头引擎，合上笔记本后智能体仍可继续工作。",
      cloudTitle: "Zeron Cloud",
      cloudBody: "为会话分配独立托管主机，空闲时自动进入休眠。",
    },
    downloads: {
      statementLead: "下载 Zeron+。",
      statementRest: "面向 Windows x64 与 macOS Apple Silicon 的免费开源构建。",
      versionBefore: "最新版本为 ",
      versionMid: "（基于 ",
      versionAfter: "）。",
      allReleases: "全部版本",
      quickInstall: "快速安装",
      winCmdLabel: "Windows x64（PowerShell，无需管理员权限）",
      macCmdLabel: "macOS 13+ Apple Silicon（终端）",
      quickHint:
        "推荐：通过 HTTPS 下载，不触发浏览器隔离标记，自动校验 Ed25519 清单签名与 SHA-256 哈希，并完整保留现有会话与设置。",
      directFiles: "直接下载",
      downloadBtn: "下载",
      builds: {
        macos: {
          detail: "Apple silicon · dmg",
          label: "下载 macOS 版",
          hint: "Apple silicon · DMG",
        },
        "macos-tar": {
          detail: "Apple silicon · app.tar.gz",
          label: "下载 macOS 版",
          hint: "Apple silicon · 应用压缩包",
        },
        windows: {
          detail: "x64 · 安装包",
          label: "下载 Windows 版",
          hint: "Windows x64 · 安装包",
        },
        "windows-portable": {
          detail: "x64 · 便携压缩包",
          label: "下载 Windows 版",
          hint: "Windows x64 · 便携 ZIP",
        },
      },
      scenarios: "安装场景",
      freshTitle: "全新安装。",
      freshBodyHtml:
        "Windows 默认安装到当前用户目录 <code>%LOCALAPPDATA%\\Programs\\Zeron</code>，并创建开始菜单快捷方式与 <code>zeron://</code> 协议。macOS 安装到 <code>/Applications/Zeron.app</code>（必要时回退至 <code>~/Applications</code>）。Linux 与 Intel Mac 用户可使用 <code>cargo build --release --locked</code> 从源码构建。",
      existingTitle: "已安装官方 zeron.sh 或旧版自定义构建。",
      existingBodyHtml:
        "沿用相同的 Windows AppId，原地升级不会产生重复安装或数据库冲突。Windows 上若 Zeron 正在运行，<code>install.ps1</code> 会热替换文件而不会终止活动会话，并提示你在空闲时重启。旧 Beta 渠道仍可通过 <code>/beta/manifest.json</code> 正常解析。用户数据始终保留在 <code>%LOCALAPPDATA%\\Zeron</code> 或 <code>~/Library/Application Support/Zeron</code>。",
      revertTitle: "切回官方 Zeron。",
      revertBodyHtml:
        '前往 <a class="inline-link" href="https://zeron.sh">zeron.sh</a> 下载官方安装包并覆盖安装即可。你的会话、账号、MCP 服务器和设置都不会丢失。',
      signing: "签名与校验和",
      signingBodyHtml:
        "不使用商业代码签名证书（Windows 未签名，macOS 采用 ad-hoc 签名）。手动下载时：Windows 首次运行请点击 <em>More info</em> 再点 <em>Run anyway</em>，后续应用内更新不再触发 SmartScreen。macOS 请将 <code>Zeron.app</code> 拖入 Applications 并执行 <code>xattr -dr com.apple.quarantine /Applications/Zeron.app</code>。ad-hoc 更新后 macOS 可能会重新请求麦克风或钥匙串权限。",
      fpLabel: "Ed25519 指纹：",
      checksumFallbackHtml:
        '实时 SHA-256 校验和从 <code>/release-info.json</code> 加载，或前往 <a class="inline-link" href="https://github.com/inanitynoupcase/zeron-plus/releases/latest" data-release-notes>GitHub Releases</a> 查看。',
      releaseNotes: "发布说明与校验和",
    },
    copy: {
      idle: "复制",
      copied: "已复制",
      ariaLabel: "复制命令",
    },
    footer: {
      about: "面向 Windows x64 与 macOS Apple Silicon 的 Zeron 定制桌面版。",
      colBuild: "构建",
      colSource: "源码",
      colUpstream: "上游",
      releases: "发布版本",
      license: "MIT 许可证",
      baseLeft: "MIT 许可证。基于上游 zeronsh/zeron 构建。",
      baseRight: "无商业代码签名证书。Ed25519 清单 + SHA-256 校验。",
    },
    notFound: {
      pageTitle: "页面不存在 | Zeron+",
      title: "这里没有页面",
      lead: "链接可能已失效，或地址输入有误。",
      back: "返回 Zeron+",
    },
  },
};

export function lookupMessage(locale: Locale, key: string): string | undefined {
  let cursor: unknown = MESSAGES[locale];
  for (const part of key.split(".")) {
    if (cursor === null || typeof cursor !== "object") return undefined;
    if (Array.isArray(cursor)) {
      const idx = Number(part);
      if (!Number.isInteger(idx) || idx < 0 || idx >= cursor.length) return undefined;
      cursor = cursor[idx];
    } else {
      cursor = (cursor as Record<string, unknown>)[part];
    }
  }
  return typeof cursor === "string" ? cursor : undefined;
}
