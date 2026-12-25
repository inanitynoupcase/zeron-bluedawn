param(
    [string]$SourceDir = 'D:\zeron-app',
    [string]$Repo = 'inanitynoupcase/zeron-bluedawn',
    [string]$Tag = '',
    [string]$TargetBranch = '',
    [string]$GhCli = '',
    [switch]$AllowPublic,
    [switch]$KeepArchive
)

$ErrorActionPreference = 'Stop'
$env:GCM_INTERACTIVE = 'never'
$env:GIT_TERMINAL_PROMPT = '0'

function Resolve-GhClient([string]$ExplicitPath) {
    if ($ExplicitPath) {
        if (-not (Test-Path -LiteralPath $ExplicitPath -PathType Leaf)) {
            throw "Explicit GhCli path not found: $ExplicitPath"
        }
        return (Resolve-Path -LiteralPath $ExplicitPath).Path
    }
    if ($env:GH_CLI -and (Test-Path -LiteralPath $env:GH_CLI -PathType Leaf)) {
        return $env:GH_CLI
    }
    $cmd = Get-Command gh -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    throw "gh CLI not found on PATH. Install GitHub CLI or pass -GhCli / set `$env:GH_CLI."
}

$ghExe = Resolve-GhClient $GhCli

$repoJsonRaw = (& $ghExe repo view $Repo --json isPrivate,nameWithOwner 2>&1 | Out-String).Trim()
if ($LASTEXITCODE -ne 0) {
    throw "Failed to inspect repo '$Repo': $repoJsonRaw"
}
$repoInfo = $repoJsonRaw | ConvertFrom-Json
if ($repoInfo.isPrivate -ne $true -and -not $AllowPublic) {
    throw "Refusing to publish release to public repo '$Repo' without -AllowPublic."
}

$repoRoot = Split-Path $PSScriptRoot -Parent
$installerPath = Join-Path $PSScriptRoot 'install-standalone.ps1'
$handoffPath = Join-Path $repoRoot 'docs\custom-handoff.md'
if (-not (Test-Path -LiteralPath $installerPath -PathType Leaf)) {
    throw "Missing installer script: $installerPath"
}
if (-not (Test-Path -LiteralPath $handoffPath -PathType Leaf)) {
    throw "Missing handoff document: $handoffPath"
}

$sourceFull = [IO.Path]::GetFullPath($SourceDir).TrimEnd('\')
$betaRoot = Join-Path $sourceFull 'beta'
if (-not (Test-Path -LiteralPath $betaRoot -PathType Container)) {
    throw "Missing beta folder under $sourceFull"
}

$verEntry = Get-ChildItem -Directory -LiteralPath $betaRoot |
    Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'package-manifest.json') -PathType Leaf } |
    Sort-Object {
        $v = $null
        if ([Version]::TryParse(($_.Name -replace '-.*$', ''), [ref]$v)) { $v } else { [Version]'0.0.0' }
    } -Descending |
    Select-Object -First 1
if (-not $verEntry) {
    throw "No packaged version with package-manifest.json found under $betaRoot"
}

$verDir = $verEntry.FullName
$manifestPath = Join-Path $verDir 'package-manifest.json'
$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
$version = [string]$manifest.engine_version
if (-not $version) { $version = $verEntry.Name }

$uiExe = Join-Path $sourceFull 'zeron.exe'
$launcherCmd = Join-Path $sourceFull 'Launch-Zeron.cmd'
$engineExe = Join-Path $verDir 'engine\zeron.exe'
foreach ($req in @($uiExe, $launcherCmd, $engineExe)) {
    if (-not (Test-Path -LiteralPath $req -PathType Leaf)) {
        throw "Missing required packaged file: $req"
    }
}

$verifyProc = Start-Process -FilePath $uiExe -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
if ($verifyProc.ExitCode -ne 0) {
    throw "Packaged layout verification failed (--verify-package exit code $($verifyProc.ExitCode))"
}

$uiSha = (Get-FileHash -LiteralPath $uiExe -Algorithm SHA256).Hash.ToLowerInvariant()
$engineSha = (Get-FileHash -LiteralPath $engineExe -Algorithm SHA256).Hash.ToLowerInvariant()
$builtinsDigest = (& $engineExe --builtin-plugins-digest 2>&1 | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $builtinsDigest -notmatch '\A[0-9a-f]{64}\z') {
    throw "Failed to read --builtin-plugins-digest from $engineExe"
}

$gitSha = (git -C $repoRoot rev-parse --short HEAD 2>$null | Out-String).Trim()
if (-not $gitSha) {
    throw "Failed to resolve git short HEAD in $repoRoot"
}

if (-not $Tag) {
    $Tag = "custom-v$version-$gitSha"
}
if (-not $TargetBranch) {
    $baseVer = $version -replace '^(\d+\.\d+\.\d+).*$', '$1'
    $TargetBranch = "custom/$baseVer"
}

$tarExe = 'C:\Windows\system32\tar.exe'
if (-not (Test-Path -LiteralPath $tarExe -PathType Leaf)) {
    throw "Missing Windows tar.exe at $tarExe"
}

$archiveName = "zeron-custom-$version-$gitSha-win-x64.tar.gz"
$tempDir = Join-Path ([IO.Path]::GetTempPath()) "zeron-publish-$(Get-Date -Format 'yyyyMMddHHmmss')-$PID"
New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
$archivePath = Join-Path $tempDir $archiveName
$sumsPath = Join-Path $tempDir 'SHA256SUMS.txt'
$notesPath = Join-Path $tempDir 'release-notes.md'

try {
    & $tarExe -czf $archivePath -C $sourceFull `
        'zeron.exe' `
        'Launch-Zeron.cmd' `
        "beta/$version/engine/zeron.exe" `
        "beta/$version/ui" `
        "beta/$version/plugins-builtin" `
        "beta/$version/package-manifest.json"
    if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE" }

    $archiveEntries = & $tarExe -tzf $archivePath
    if ($LASTEXITCODE -ne 0) { throw "tar listing failed with exit code $LASTEXITCODE" }
    $forbidden = $archiveEntries | Where-Object { $_ -match '\.old\.|zeron-update\.json|voice-gemini-key|\.env$' }
    if ($forbidden) {
        throw "Archive contains forbidden entries: $($forbidden -join ', ')"
    }

    $archiveItem = Get-Item -LiteralPath $archivePath
    $archiveSha = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText($sumsPath, "$archiveSha  $archiveName`n", [Text.UTF8Encoding]::new($false))

    $notes = @"
## Zeron Custom v$version ($gitSha) — Windows x64

Private prebuilt release for standalone Windows x64 machines (no Tailscale or Rust toolchain required).

### Hashes
- ``$archiveName``: ``$archiveSha`` ($($archiveItem.Length) bytes)
- ``zeron.exe`` (UI): ``$uiSha``
- ``beta/$version/engine/zeron.exe``: ``$engineSha``
- ``BUILTINS_DIGEST``: ``$builtinsDigest``

### Install / Update (no Tailscale required)
With ``gh`` authenticated as ``inanitynoupcase``:
````powershell
powershell -ExecutionPolicy Bypass -File .\install-standalone.ps1 -InstallDir D:\Zeron
````

Without ``gh`` (using a GitHub PAT with ``repo`` scope):
````powershell
`$env:GH_TOKEN = '<PAT>'
powershell -ExecutionPolicy Bypass -File .\install-standalone.ps1 -InstallDir D:\Zeron
````

Offline (downloaded ``$archiveName``):
````powershell
powershell -ExecutionPolicy Bypass -File .\install-standalone.ps1 -InstallDir D:\Zeron -ArchivePath .\$archiveName
````

See ``custom-handoff.md`` attached to this release for the full diff vs stock Zeron v$version, per-machine local files (``voice-gemini-key``, ``peer-search-roots.json``), and maintainer rebase workflow.
"@
    [IO.File]::WriteAllText($notesPath, $notes, [Text.UTF8Encoding]::new($false))

    $assets = @($archivePath, $sumsPath, $installerPath, $handoffPath)

    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $ghExe release view $Tag --repo $Repo 2>&1 | Out-Null
        $exists = ($LASTEXITCODE -eq 0)
    } finally {
        $ErrorActionPreference = $prevEap
        $global:LASTEXITCODE = 0
    }

    if ($exists) {
        & $ghExe release upload $Tag @assets --repo $Repo --clobber
        if ($LASTEXITCODE -ne 0) { throw "gh release upload failed with exit code $LASTEXITCODE" }
        & $ghExe release edit $Tag --repo $Repo --title "Zeron Custom v$version ($gitSha)" --notes-file $notesPath --latest
        if ($LASTEXITCODE -ne 0) { throw "gh release edit failed with exit code $LASTEXITCODE" }
    } else {
        & $ghExe release create $Tag @assets --repo $Repo --target $TargetBranch --title "Zeron Custom v$version ($gitSha)" --notes-file $notesPath --latest
        if ($LASTEXITCODE -ne 0) { throw "gh release create failed with exit code $LASTEXITCODE" }
    }

    $releaseUrl = (& $ghExe release view $Tag --repo $Repo --json url --jq '.url' 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "Failed to fetch release URL for $Tag" }

    Write-Output "RELEASE_URL=$releaseUrl"
    Write-Output "TAG=$Tag"
    Write-Output "VERSION=$version"
    Write-Output "ARCHIVE_NAME=$archiveName"
    Write-Output "ARCHIVE_BYTES=$($archiveItem.Length)"
    Write-Output "ARCHIVE_SHA256=$archiveSha"
    Write-Output "UI_SHA256=$uiSha"
    Write-Output "ENGINE_SHA256=$engineSha"
    Write-Output "BUILTINS_DIGEST=$builtinsDigest"
    if ($KeepArchive) {
        $keptPath = Join-Path ([IO.Path]::GetTempPath()) $archiveName
        Copy-Item -LiteralPath $archivePath -Destination $keptPath -Force
        Write-Output "ARCHIVE_PATH=$keptPath"
    }
} finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
