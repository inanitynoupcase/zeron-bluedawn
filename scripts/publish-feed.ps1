param(
    [string]$SourceDir = 'D:\zeron-app',
    [string]$FeedConfig = "$env:USERPROFILE\.config\zeron-custom\feed.json",
    [int]$KeepVersions = 2,
    [switch]$AlsoGitHub
)

$ErrorActionPreference = 'Stop'
$env:GCM_INTERACTIVE = 'never'
$env:GIT_TERMINAL_PROMPT = '0'

if (-not (Test-Path -LiteralPath $FeedConfig -PathType Leaf)) {
    throw "Missing feed config: $FeedConfig"
}
$cfg = Get-Content -LiteralPath $FeedConfig -Raw | ConvertFrom-Json
$vpsHost = [string]$cfg.vps_host
$vpsDataDir = [string]$cfg.vps_data_dir
$baseUrl = ([string]$cfg.base_url).TrimEnd('/')
$secretSlug = ([string]$cfg.secret_slug).Trim('/')
foreach ($req in @($vpsHost, $vpsDataDir, $baseUrl, $secretSlug)) {
    if (-not $req) {
        throw "Feed config '$FeedConfig' missing required field (vps_host, vps_data_dir, base_url, secret_slug)."
    }
}
if ($baseUrl -notmatch '^https://') {
    throw "base_url must use https://."
}
if ($secretSlug -notmatch '^[A-Za-z0-9_-]{12,}$') {
    throw "secret_slug must be at least 12 safe URL characters."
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

$version = $verEntry.Name
$verDir = $verEntry.FullName
$uiExe = Join-Path $sourceFull 'zeron.exe'
$engineExe = Join-Path $verDir 'engine\zeron.exe'
$manifestFile = Join-Path $verDir 'package-manifest.json'
foreach ($req in @($uiExe, $engineExe, $manifestFile)) {
    if (-not (Test-Path -LiteralPath $req -PathType Leaf)) {
        throw "Missing required packaged file: $req"
    }
}

$vp = Start-Process -FilePath $uiExe -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
if ($vp.ExitCode -ne 0) {
    throw "Packaged layout verification failed (--verify-package exit code $($vp.ExitCode))"
}

function Get-ExeVersion([string]$ExePath) {
    $tmpOut = [IO.Path]::GetTempFileName()
    try {
        $p = Start-Process -FilePath $ExePath -ArgumentList '--version' -Wait -PassThru -NoNewWindow -RedirectStandardOutput $tmpOut
        if ($p.ExitCode -ne 0) { throw "$ExePath --version exited $($p.ExitCode)" }
        return (Get-Content -LiteralPath $tmpOut -Raw).Trim()
    } finally {
        Remove-Item -LiteralPath $tmpOut -Force -ErrorAction SilentlyContinue
    }
}

$uiVer = Get-ExeVersion $uiExe
$engineVer = Get-ExeVersion $engineExe
if ($uiVer -ne "zeron $version") {
    throw "UI version mismatch: expected 'zeron $version', got '$uiVer'"
}
if ($engineVer -ne "zeron $version") {
    throw "Engine version mismatch: expected 'zeron $version', got '$engineVer'"
}

$zipName = "zeron-$version-windows-x86_64.zip"
$tempDir = Join-Path ([IO.Path]::GetTempPath()) "zeron-feed-$(Get-Date -Format 'yyyyMMddHHmmss')-$PID"
New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
$zipPath = Join-Path $tempDir $zipName
$manifestOut = Join-Path $tempDir 'manifest.json'
$latestOut = Join-Path $tempDir 'latest.txt'

try {
    $pyPack = @'
import os, sys, zipfile
from pathlib import Path

source_dir = Path(sys.argv[1])
version = sys.argv[2]
zip_path = Path(sys.argv[3])

forbidden_parts = (".old.", "zeron-update.json", "voice-gemini-key")

def is_forbidden(arc: str) -> bool:
    low = arc.lower()
    if any(p in low for p in forbidden_parts):
        return True
    name = low.rsplit("/", 1)[-1]
    if name == ".env" or name.endswith(".env"):
        return True
    return False

ver_rel = Path("beta") / version
entries = [
    source_dir / "zeron.exe",
    source_dir / ver_rel / "engine" / "zeron.exe",
    source_dir / ver_rel / "package-manifest.json",
]
for sub in ("ui", "plugins-builtin"):
    sub_dir = source_dir / ver_rel / sub
    for dp, _, fns in os.walk(sub_dir):
        for fn in sorted(fns):
            entries.append(Path(dp) / fn)

count = 0
with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
    for p in entries:
        arc = p.relative_to(source_dir).as_posix()
        if is_forbidden(arc):
            raise RuntimeError(f"Refusing to pack forbidden entry: {arc}")
        zf.write(p, arcname=arc)
        count += 1
print(f"ZIP_ENTRIES={count}")
'@
    $pyPack | python - $sourceFull $version $zipPath
    if ($LASTEXITCODE -ne 0) { throw "Python zip packing failed ($LASTEXITCODE)" }

    $tarExe = 'C:\Windows\System32\tar.exe'
    & $tarExe -tf $zipPath | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "tar.exe -tf failed to read $zipName ($LASTEXITCODE)" }

    $zipItem = Get-Item -LiteralPath $zipPath
    $zipSha = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()

    $manifestObj = [ordered]@{
        version       = $version
        engineVersion = $version
        files         = [ordered]@{
            $zipName = [ordered]@{
                sha256 = $zipSha
            }
        }
    }
    [IO.File]::WriteAllText($manifestOut, ($manifestObj | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText($latestOut, "$version`n", [Text.UTF8Encoding]::new($false))

    $remoteDirScp = $vpsDataDir.Replace('\', '/')
    & scp -o BatchMode=yes -o ConnectTimeout=15 $zipPath "${vpsHost}:${remoteDirScp}/${zipName}.new"
    if ($LASTEXITCODE -ne 0) { throw "SCP zip failed ($LASTEXITCODE)" }
    & scp -o BatchMode=yes -o ConnectTimeout=15 $manifestOut "${vpsHost}:${remoteDirScp}/manifest.json.new"
    if ($LASTEXITCODE -ne 0) { throw "SCP manifest.json failed ($LASTEXITCODE)" }
    & scp -o BatchMode=yes -o ConnectTimeout=15 $latestOut "${vpsHost}:${remoteDirScp}/latest.txt.new"
    if ($LASTEXITCODE -ne 0) { throw "SCP latest.txt failed ($LASTEXITCODE)" }

    $swapScript = @"
`$ErrorActionPreference = 'Stop'
`$dir = '$vpsDataDir'
Move-Item -Force -LiteralPath (Join-Path `$dir '$zipName.new') -Destination (Join-Path `$dir '$zipName')
Move-Item -Force -LiteralPath (Join-Path `$dir 'manifest.json.new') -Destination (Join-Path `$dir 'manifest.json')
Move-Item -Force -LiteralPath (Join-Path `$dir 'latest.txt.new') -Destination (Join-Path `$dir 'latest.txt')
`$zips = @(Get-ChildItem -LiteralPath `$dir -Filter 'zeron-*.zip' -File | Sort-Object LastWriteTime -Descending)
if (`$zips.Count -gt $KeepVersions) {
    foreach (`$old in `$zips[$KeepVersions..(`$zips.Count - 1)]) {
        Remove-Item -LiteralPath `$old.FullName -Force
        Write-Output ('PRUNED=' + `$old.Name)
    }
}
Write-Output ('VPS_FILES=' + ((Get-ChildItem -LiteralPath `$dir -File | Select-Object -ExpandProperty Name) -join ','))
"@
    $encSwap = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($swapScript))
    & ssh -o BatchMode=yes -o ConnectTimeout=15 $vpsHost "powershell -NoProfile -EncodedCommand $encSwap"
    if ($LASTEXITCODE -ne 0) { throw "VPS atomic swap failed ($LASTEXITCODE)" }

    $feedBase = "$baseUrl/$secretSlug/releases"
    $m1 = Invoke-RestMethod -Uri "$feedBase/manifest.json" -Method Get -TimeoutSec 20
    if ($m1.version -ne $version -or $m1.files.$zipName.sha256 -ne $zipSha) {
        throw "Live manifest.json mismatch (got version=$($m1.version))"
    }
    $m2 = Invoke-RestMethod -Uri "$feedBase/beta/manifest.json" -Method Get -TimeoutSec 20
    if ($m2.version -ne $version) {
        throw "Live beta/manifest.json mismatch (got version=$($m2.version))"
    }
    $headResp = Invoke-WebRequest -Uri "$feedBase/$zipName" -Method Head -UseBasicParsing -TimeoutSec 20
    $remoteLen = [int64]$headResp.Headers['Content-Length']
    if ($headResp.StatusCode -ne 200 -or $remoteLen -ne $zipItem.Length) {
        throw "Live zip HEAD mismatch (status=$($headResp.StatusCode) len=$remoteLen expected=$($zipItem.Length))"
    }
    try {
        $rootResp = Invoke-WebRequest -Uri "$baseUrl/" -Method Get -UseBasicParsing -TimeoutSec 15 -ErrorAction Stop
        throw "Expected root URL to return 404, got $($rootResp.StatusCode)"
    } catch {
        $code = $null
        if ($_.Exception.Response) { $code = [int]$_.Exception.Response.StatusCode }
        if ($code -ne 404) { throw "Expected root URL 404, got: $code ($($_.Exception.Message))" }
    }

    Write-Output "FEED_PUBLISHED=OK"
    Write-Output "VERSION=$version"
    Write-Output "ZIP_NAME=$zipName"
    Write-Output "ZIP_BYTES=$($zipItem.Length)"
    Write-Output "ZIP_SHA256=$zipSha"
    Write-Output "LIVE_ROOT_STATUS=404"
} finally {
    if (Test-Path -LiteralPath $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if ($AlsoGitHub) {
    $ghPub = Join-Path $PSScriptRoot 'publish-release.ps1'
    & powershell -ExecutionPolicy Bypass -File $ghPub -SourceDir $sourceFull
    if ($LASTEXITCODE -ne 0) { throw "publish-release.ps1 failed ($LASTEXITCODE)" }
}
