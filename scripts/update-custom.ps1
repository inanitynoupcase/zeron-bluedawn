param(
    [switch]$CheckOnly,
    [switch]$SkipRebase,
    [switch]$SkipTests,
    [switch]$HotSwap,
    [string]$DeployDir = 'D:\zeron-app',
    [string]$Branch = 'custom/antigravity-clean-multi',
    [string]$CustomVersion = '',
    [string]$ReleasesUrl = ''
)

$ErrorActionPreference = 'Stop'
$env:GCM_INTERACTIVE = 'never'
$env:GIT_TERMINAL_PROMPT = '0'
$env:LUAU_CXXFLAGS = '-DNDEBUG'
$env:ZERON_AUTO_UPDATE = '0'
if ($CustomVersion) {
    if ($CustomVersion -notmatch '^\d+\.\d+\.\d+(?:\.\d+)?(?:-beta\.\d+)?$') {
        throw "Invalid -CustomVersion '$CustomVersion'. Expected e.g. 0.3.39.1 or 0.3.39-beta.1."
    }
    $env:ZERON_ENGINE_VERSION = $CustomVersion
    $env:ZERON_BETA_VERSION = $CustomVersion
}
if ($ReleasesUrl) {
    $trimmedUrl = $ReleasesUrl.Trim().TrimEnd('/')
    if ($trimmedUrl -notmatch '^https://[^/?#@]+' -or $trimmedUrl -match '[?#@]') {
        throw "Invalid -ReleasesUrl: must use https:// without credentials, query, or fragment."
    }
    $ReleasesUrl = $trimmedUrl
}
# Force MSVC cl.exe to parse UTF-8 sources cleanly on non-UTF-8 Windows codepages (e.g. CP936).
if (-not ($env:CL -match '(?:^|\s)/utf-8(?:\s|$)')) {
    $env:CL = if ($env:CL) { "$env:CL /utf-8" } else { '/utf-8' }
}

# Ensure VS BuildTools bundled cmake is on PATH when not already available.
if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) {
    $vsCmake = @(
        'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin',
        'C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin',
        'C:\Program Files\CMake\bin'
    ) | Where-Object { Test-Path -LiteralPath (Join-Path $_ 'cmake.exe') } | Select-Object -First 1
    if ($vsCmake) {
        $env:Path = "$vsCmake;$env:Path"
        $env:CMAKE = Join-Path $vsCmake 'cmake.exe'
        Write-Host "Using bundled cmake from $vsCmake" -ForegroundColor DarkGray
    }
}

$root = Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $root

function Invoke-Step([string]$Name, [scriptblock]$Action) {
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "$Name failed with exit code $LASTEXITCODE"
    }
}

$currentBranch = (git rev-parse --abbrev-ref HEAD).Trim()
if ($currentBranch -ne $Branch) {
    throw "Expected branch '$Branch', got '$currentBranch'. Switch first or pass -Branch."
}

$dirty = (git status --porcelain)
if (-not $SkipRebase -and $dirty) {
    throw "Working tree is dirty. Commit or stash changes before rebasing."
}

if (-not $SkipRebase) {
    $isShallow = (git rev-parse --is-shallow-repository).Trim() -eq 'true'
    if ($isShallow) {
        Invoke-Step 'Unshallow origin/main' { git fetch --unshallow origin main }
    } else {
        Invoke-Step 'Fetch origin/main' { git fetch origin main }
    }
    $behind = [int](git rev-list --count HEAD..origin/main)
    if ($behind -eq 0) {
        Write-Host "Already up to date with origin/main." -ForegroundColor Green
        if ($CheckOnly) { exit 0 }
    } else {
        Write-Host "$behind new commit(s) on origin/main." -ForegroundColor Yellow
        if ($CheckOnly) { exit 0 }
        git rebase origin/main
        if ($LASTEXITCODE -ne 0) {
            git rebase --abort | Out-Null
            throw "Rebase onto origin/main conflicted and was aborted cleanly. Resolve manually on '$Branch'."
        }
    }
} elseif ($CheckOnly) {
    Write-Host "CheckOnly with SkipRebase: branch '$currentBranch' at $(git rev-parse --short HEAD)"
    exit 0
}

if (-not $SkipTests) {
    Invoke-Step 'Test zeron-proto plan_usage' { cargo test -p zeron-proto plan_usage:: }
    Invoke-Step 'Test zeron-harness acp' { cargo test -p zeron-harness --lib acp:: -- --skip a_sign_in_into_its_own_home_reads_that_homes_method }
    Invoke-Step 'Test zeron-engine agent_accounts' { cargo test -p zeron-engine --lib agent_accounts:: }
    Invoke-Step 'Test zeron-engine workspace_files' { cargo test -p zeron-engine --lib workspace_files:: }
    Invoke-Step 'Test zeron-engine doc_host' { cargo test -p zeron-engine --lib doc_host:: }
    Invoke-Step 'Test zeron-voice cloud' { cargo test -p zeron-voice --lib cloud:: }
    Push-Location (Join-Path $root 'apps/zgx')
    try {
        Invoke-Step 'Test zgx design_lint' { cargo test --manifest-path Cargo.toml --target-dir target --test design_lint }
        Invoke-Step 'Test zgx dictation' { cargo test --manifest-path Cargo.toml --target-dir target --test dictation }
    } finally {
        Pop-Location
    }
}

# Compliance audit: ensure no direct CCPA / custom UA calls leaked back in runtime paths.
$badHits = @()
foreach ($target in @(
    @{ Path = 'crates/engine/src/agent_accounts/usage.rs'; Pattern = 'antigravity/acp/zeron|retrieveUserQuotaSummary|loadCodeAssist|cloudcode-pa' },
    @{ Path = 'crates/harness/src/acp/antigravity_eligibility.rs'; Pattern = 'loadCodeAssist|cloudcode-pa|reqwest' }
)) {
    $hits = Select-String -LiteralPath (Join-Path $root $target.Path) -Pattern $target.Pattern -ErrorAction SilentlyContinue
    if ($hits) { $badHits += $hits }
}
if ($badHits.Count -gt 0) {
    $badHits | ForEach-Object { Write-Host "$($_.Path):$($_.LineNumber): $($_.Line)" -ForegroundColor Red }
    throw "Compliance audit failed: direct Google Code Assist reference found!"
}

Invoke-Step 'Build release engine (zeron.exe)' {
    cargo build --release --locked -p zeron
}
$engineBuilt = (Resolve-Path -LiteralPath (Join-Path $root 'target/release/zeron.exe')).Path

$verOut = (& $engineBuilt --version | Out-String).Trim()
if ($verOut -notmatch '^zeron (\d+\.\d+\.\d+(?:\.\d+)?(?:-beta\.\d+)?)$') {
    throw "Unexpected engine version output: '$verOut'"
}
$version = $Matches[1]
Write-Host "Built engine version: $version" -ForegroundColor Green

$env:ZERON_BETA_VERSION = $version
Push-Location (Join-Path $root 'apps/zgx')
try {
    Invoke-Step 'Build release desktop UI (zeron-zgx.exe)' {
        cargo build --release --locked --features beta --manifest-path Cargo.toml --target-dir target
    }
} finally {
    Pop-Location
}
$uiBuilt = (Resolve-Path -LiteralPath (Join-Path $root 'apps/zgx/target/release/zeron-zgx.exe')).Path

# Detect whether current script is a descendant of a process running from DeployDir.
function Test-IsSelfAncestorOfDeploy([string]$TargetDir) {
    $map = @{}
    foreach ($p in (Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)) {
        $map[[int]$p.ProcessId] = $p
    }
    $cur = [int]$PID
    $visited = @{}
    while ($cur -gt 0 -and -not $visited.ContainsKey($cur)) {
        $visited[$cur] = $true
        $entry = $map[$cur]
        if (-not $entry) { break }
        if ($entry.ExecutablePath -and $entry.ExecutablePath.StartsWith($TargetDir, [StringComparison]::OrdinalIgnoreCase)) {
            return $true
        }
        $cur = [int]$entry.ParentProcessId
    }
    return $false
}

function Copy-DirClean([string]$From, [string]$To, [switch]$StripDotfiles) {
    if (Test-Path -LiteralPath $To) { Remove-Item -LiteralPath $To -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $To | Out-Null
    robocopy $From $To /E /NFL /NDL /NJH /NJS /NP /XD .zgx /XF .lock .DS_Store | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy $From -> $To failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
    if ($StripDotfiles) {
        Get-ChildItem -Force -Recurse -LiteralPath $To |
            Where-Object { $_.Name.StartsWith('.') } |
            Sort-Object { $_.FullName.Length } -Descending |
            ForEach-Object {
                if (Test-Path -LiteralPath $_.FullName) { Remove-Item -LiteralPath $_.FullName -Recurse -Force }
            }
    }
}

$deployFull = [IO.Path]::GetFullPath($DeployDir).TrimEnd('\')
$useHotSwap = $HotSwap.IsPresent
if (-not $useHotSwap -and (Test-IsSelfAncestorOfDeploy $deployFull)) {
    Write-Host "Running inside a descendant of $deployFull; switching to -HotSwap so the live engine is not killed." -ForegroundColor Yellow
    $useHotSwap = $true
}

if (-not $useHotSwap) {
    # Stop any running zeron.exe / zeron-engine.exe from DeployDir before replacing binaries.
    $running = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith($deployFull, [StringComparison]::OrdinalIgnoreCase)
    }
    foreach ($proc in $running) {
        Write-Host "Stopping running process $($proc.Name) (PID $($proc.ProcessId))..."
        Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue
    }
    if ($running) { Start-Sleep -Milliseconds 800 }
}

# Stage exact Windows layout (omitting zeron-update.json so official auto-updater never overwrites custom build).

function Get-StagedBuiltinsDigest($BuiltinsSha256) {
    $ms = [IO.MemoryStream]::new()
    try {
        $utf8 = [Text.Encoding]::UTF8
        $header = $utf8.GetBytes("zeron-builtins-v1`n")
        $ms.Write($header, 0, $header.Length)
        [string[]]$pluginIds = @($BuiltinsSha256.Keys)
        [Array]::Sort($pluginIds, [StringComparer]::Ordinal)
        foreach ($pluginId in $pluginIds) {
            $files = $BuiltinsSha256[$pluginId]
            $pidBytes = $utf8.GetBytes($pluginId)
            $pidLen = [BitConverter]::GetBytes([uint64]$pidBytes.Length)
            [string[]]$relPaths = @($files.Keys)
            [Array]::Sort($relPaths, [StringComparer]::Ordinal)
            foreach ($relPath in $relPaths) {
                $relBytes = $utf8.GetBytes($relPath)
                $relLen = [BitConverter]::GetBytes([uint64]$relBytes.Length)
                $digBytes = $utf8.GetBytes(([string]$files[$relPath]).ToLowerInvariant())
                $digLen = [BitConverter]::GetBytes([uint64]$digBytes.Length)
                $ms.Write($pidLen, 0, 8); $ms.Write($pidBytes, 0, $pidBytes.Length)
                $ms.Write($relLen, 0, 8); $ms.Write($relBytes, 0, $relBytes.Length)
                $ms.Write($digLen, 0, 8); $ms.Write($digBytes, 0, $digBytes.Length)
            }
        }
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            ($sha.ComputeHash($ms.ToArray()) | ForEach-Object { $_.ToString('x2') }) -join ''
        } finally { $sha.Dispose() }
    } finally { $ms.Dispose() }
}

New-Item -ItemType Directory -Force -Path $deployFull | Out-Null
$betaRoot = Join-Path $deployFull 'beta'
$verDir = Join-Path $betaRoot $version
$stageRoot = if ($useHotSwap) { "$deployFull-stage-$(Get-Date -Format 'yyyyMMddHHmmss')" } else { $null }
$stageVer = if ($useHotSwap) { Join-Path $stageRoot "beta\$version" } else { $verDir }
if ($useHotSwap) {
    if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
    New-Item -ItemType Directory -Force -Path (Join-Path $stageVer 'engine') | Out-Null
} else {
    if (Test-Path -LiteralPath $verDir) { Remove-Item -LiteralPath $verDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path (Join-Path $verDir 'engine') | Out-Null
}

# Configure zeron-update.json: write custom feed when passed; otherwise remove only upstream zeron.sh configs.
$updateJson = Join-Path $deployFull 'zeron-update.json'
if ($ReleasesUrl) {
    $cfgJson = ([ordered]@{ releases_url = $ReleasesUrl } | ConvertTo-Json)
    [IO.File]::WriteAllText($updateJson, $cfgJson, [Text.UTF8Encoding]::new($false))
    Write-Host "Configured custom update feed in zeron-update.json." -ForegroundColor DarkGray
} elseif (Test-Path -LiteralPath $updateJson) {
    $existingCfg = Get-Content -LiteralPath $updateJson -Raw -ErrorAction SilentlyContinue
    if ($existingCfg -match 'zeron\.sh') {
        Remove-Item -LiteralPath $updateJson -Force
        Write-Host "Removed upstream zeron.sh zeron-update.json." -ForegroundColor DarkGray
    } else {
        Write-Host "Preserving existing custom zeron-update.json." -ForegroundColor DarkGray
    }
}

$targetUiExe = if ($useHotSwap) { Join-Path $stageRoot 'zeron.exe' } else { Join-Path $deployFull 'zeron.exe' }
Copy-Item -LiteralPath $uiBuilt -Destination $targetUiExe -Force
Copy-Item -LiteralPath $engineBuilt -Destination (Join-Path $stageVer 'engine\zeron.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination $deployFull -Force

Copy-DirClean (Join-Path $root 'apps/zgx/ui') (Join-Path $stageVer 'ui')
$uiTests = Join-Path $stageVer 'ui/tests'
if (Test-Path -LiteralPath $uiTests) { Remove-Item -LiteralPath $uiTests -Recurse -Force }

Copy-DirClean (Join-Path $root 'apps/zgx/plugins-builtin') (Join-Path $stageVer 'plugins-builtin') -StripDotfiles
$sdk = Join-Path $root 'apps/zgx/plugins-sdk/zeron.luau'
foreach ($dir in Get-ChildItem -Directory -LiteralPath (Join-Path $stageVer 'plugins-builtin')) {
    Copy-Item -LiteralPath $sdk -Destination (Join-Path $dir.FullName 'zeron.luau') -Force
}

$engineSha = (Get-FileHash -LiteralPath (Join-Path $stageVer 'engine\zeron.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
$uiRoot = (Resolve-Path -LiteralPath (Join-Path $stageVer 'ui')).Path.TrimEnd('\', '/')
$uiFiles = @()
$uiSha = [ordered]@{}
foreach ($f in (Get-ChildItem -File -Force -Recurse -LiteralPath $uiRoot | Sort-Object FullName)) {
    $rel = $f.FullName.Substring($uiRoot.Length + 1).Replace('\', '/')
    $uiFiles += $rel
    $uiSha[$rel] = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
}
$uiFiles = @($uiFiles | Sort-Object)

$builtinsMap = [ordered]@{}
$builtinsSha = [ordered]@{}
foreach ($dir in (Get-ChildItem -Directory -Force -LiteralPath (Join-Path $stageVer 'plugins-builtin') | Sort-Object Name)) {
    $pRoot = $dir.FullName.TrimEnd('\', '/')
    $pFiles = @()
    $pDigests = [ordered]@{}
    foreach ($f in (Get-ChildItem -File -Force -Recurse -LiteralPath $pRoot | Sort-Object FullName)) {
        $rel = $f.FullName.Substring($pRoot.Length + 1).Replace('\', '/')
        $pFiles += $rel
        $pDigests[$rel] = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $builtinsMap[$dir.Name] = @($pFiles | Sort-Object)
    $builtinsSha[$dir.Name] = $pDigests
}

$manifestJson = [ordered]@{
    engine_version  = $version
    engine_sha256   = $engineSha
    ui              = $uiFiles
    ui_sha256       = $uiSha
    builtins        = $builtinsMap
    builtins_sha256 = $builtinsSha
} | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path $stageVer 'package-manifest.json'), $manifestJson, [Text.UTF8Encoding]::new($false))

# Verify built-in plugin digest matches what engine embeds.
$digestProbe = (& $engineBuilt --builtin-plugins-digest 2>$null | Out-String).Trim()
if ($digestProbe -match '\A[0-9a-f]{64}\z') {
    $stagedDigest = Get-StagedBuiltinsDigest $builtinsSha
    if ($stagedDigest -ne $digestProbe) {
        throw "Built-in plugins digest mismatch: engine=$digestProbe staged=$stagedDigest"
    }
}

if ($useHotSwap) {
    $bakDir = "$deployFull-backup-$(Get-Date -Format 'yyyyMMddHHmmss')"
    New-Item -ItemType Directory -Force -Path (Join-Path $bakDir 'engine') | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $verDir 'engine') | Out-Null

    $liveUiExe = Join-Path $deployFull 'zeron.exe'
    if (Test-Path -LiteralPath $liveUiExe) {
        Move-Item -LiteralPath $liveUiExe -Destination (Join-Path $bakDir 'zeron.exe')
    }
    Move-Item -LiteralPath $targetUiExe -Destination $liveUiExe

    $liveEngineExe = Join-Path $verDir 'engine\zeron.exe'
    if (Test-Path -LiteralPath $liveEngineExe) {
        Move-Item -LiteralPath $liveEngineExe -Destination (Join-Path $bakDir 'engine\zeron.exe')
    }
    Move-Item -LiteralPath (Join-Path $stageVer 'engine\zeron.exe') -Destination $liveEngineExe

    foreach ($sub in @('ui', 'plugins-builtin')) {
        $dst = Join-Path $verDir $sub
        $src = Join-Path $stageVer $sub
        $bakSub = Join-Path $bakDir $sub
        if (Test-Path -LiteralPath $dst) {
            try {
                Move-Item -LiteralPath $dst -Destination $bakSub
                Move-Item -LiteralPath $src -Destination $dst
            } catch {
                Copy-Item -LiteralPath $dst -Destination $bakSub -Recurse -Force
                robocopy $src $dst /MIR /NFL /NDL /NJH /NJS /NP | Out-Null
                $rc = $LASTEXITCODE
                $global:LASTEXITCODE = 0
                if ($rc -ge 8) { throw "robocopy $sub failed ($rc)" }
            }
        } else {
            Move-Item -LiteralPath $src -Destination $dst
        }
    }

    $liveManifest = Join-Path $verDir 'package-manifest.json'
    if (Test-Path -LiteralPath $liveManifest) {
        Move-Item -LiteralPath $liveManifest -Destination (Join-Path $bakDir 'package-manifest.json')
    }
    Move-Item -LiteralPath (Join-Path $stageVer 'package-manifest.json') -Destination $liveManifest

    Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "Hot-swapped cleanly; previous files backed up at $bakDir" -ForegroundColor DarkGray
}

$hasCustomFeed = $false
if ($ReleasesUrl) {
    $hasCustomFeed = $true
} elseif (Test-Path -LiteralPath $updateJson) {
    $checkCfg = Get-Content -LiteralPath $updateJson -Raw -ErrorAction SilentlyContinue
    if ($checkCfg -and $checkCfg -notmatch 'zeron\.sh') {
        $hasCustomFeed = $true
    }
}
$autoUpdateLine = if ($hasCustomFeed) { "" } else { "set ZERON_AUTO_UPDATE=0`r`n" }
$launcher = @"
@echo off
${autoUpdateLine}set ZERON_ANTIGRAVITY_THOUGHTS_PROXY=0
set ZGX_POPUP_WINDOWS=0
start "" "%~dp0zeron.exe" %*
"@
Set-Content -Encoding ascii -LiteralPath (Join-Path $deployFull 'Launch-Zeron.cmd') -Value $launcher

# Prune older staged versions in beta\ only when no running process executes from them.
$livePaths = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath } | ForEach-Object { $_.ExecutablePath })
Get-ChildItem -Directory -LiteralPath $betaRoot | Where-Object { $_.Name -ne $version } | ForEach-Object {
    $oldPrefix = $_.FullName.TrimEnd('\') + '\'
    $inUse = $livePaths | Where-Object { $_.StartsWith($oldPrefix, [StringComparison]::OrdinalIgnoreCase) }
    if (-not $inUse) {
        Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
    } else {
        Write-Host "Skipping prune of $($_.FullName) (process still running inside it)." -ForegroundColor DarkGray
    }
}

Write-Host "==> Verify packaged layout (--verify-package)" -ForegroundColor Cyan
$verifyProc = Start-Process -FilePath (Join-Path $deployFull 'zeron.exe') -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
if ($verifyProc.ExitCode -ne 0) {
    throw "Verify packaged layout (--verify-package) failed with exit code $($verifyProc.ExitCode)"
}

$updateMode = if ($hasCustomFeed) { "custom feed configured" } else { "auto-update disabled" }
Write-Host "Deployed custom Zeron v$version to $deployFull ($updateMode)." -ForegroundColor Green
