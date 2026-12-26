param(
    [string]$Repo = 'inanitynoupcase/zeron-plus',
    [string]$Tag = '',
    [string]$VpsHost = $env:ZERON_VPS_HOST,
    [string]$PubKeyPath = (Join-Path $env:USERPROFILE '.config\zeron-custom\update-signing.key.pub'),
    [string]$PublicBaseUrl = 'https://zeron.bluedawn.cloud'
)

$ErrorActionPreference = 'Stop'
if (-not $VpsHost) {
    throw "Specify -VpsHost <user@host> or set `$env:ZERON_VPS_HOST."
}
$env:GCM_INTERACTIVE = 'never'
$env:GIT_TERMINAL_PROMPT = '0'

$PublicBaseUrl = $PublicBaseUrl.TrimEnd('/')
$repoRoot = Split-Path $PSScriptRoot -Parent
$distPlusDir = Join-Path $repoRoot 'dist\zeron-plus'
$astroDist = Join-Path $repoRoot 'apps\landing\dist'

if (-not (Test-Path -LiteralPath (Join-Path $astroDist 'index.html') -PathType Leaf)) {
    throw "Missing built landing page at $astroDist\index.html. Run 'npm run build' in apps/landing first."
}
if (-not (Test-Path -LiteralPath $PubKeyPath -PathType Leaf)) {
    throw "Missing public key file: $PubKeyPath"
}
$pubKeyRaw = (Get-Content -LiteralPath $PubKeyPath -Raw).Trim()
$pubKeyParts = $pubKeyRaw -split '\s+'
$pubKey = "$($pubKeyParts[0]) $($pubKeyParts[1])"
$sshKeygen = 'C:\Windows\System32\OpenSSH\ssh-keygen.exe'
$fpOut = (& $sshKeygen -lf $PubKeyPath 2>&1 | Out-String).Trim()
$fp = if ($fpOut -match '(SHA256:[A-Za-z0-9+/=]+)') { $Matches[1] } else { '' }

$apiUrl = if ($Tag) {
    "https://api.github.com/repos/$Repo/releases/tags/$Tag"
} else {
    "https://api.github.com/repos/$Repo/releases/latest"
}

$headers = @{
    Accept       = 'application/vnd.github+json'
    'User-Agent' = 'zeron-plus-vps-sync'
}
$release = Invoke-RestMethod -UseBasicParsing -Uri $apiUrl -Headers $headers
$relTag = [string]$release.tag_name
$version = $relTag -replace '^v', ''
$baseVersion = $version -replace '^(\d+\.\d+\.\d+).*$', '$1'

$tmp = Join-Path ([IO.Path]::GetTempPath()) "zeron-vps-sync-$(Get-Date -Format 'yyyyMMddHHmmss')-$PID"
$winDir = Join-Path $tmp 'win'
$macDir = Join-Path $tmp 'mac'
New-Item -ItemType Directory -Force -Path $winDir, $macDir | Out-Null

function Verify-Sig([string]$MsgPath, [string]$SigPath) {
    $signers = Join-Path $tmp 'allowed_signers'
    [IO.File]::WriteAllBytes($signers, [Text.Encoding]::UTF8.GetBytes("zeron-update namespaces=`"zeron-update`" $pubKey`n"))
    $cmdLine = "`"`"$sshKeygen`" -Y verify -f `"$signers`" -I zeron-update -n zeron-update -s `"$SigPath`" < `"$MsgPath`"`""
    $out = cmd /c $cmdLine 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "Signature verification failed for $([IO.Path]::GetFileName($MsgPath)): $out"
    }
}

function Download-AssetByName([string]$AssetName, [string]$OutPath) {
    $asset = $release.assets | Where-Object { $_.name -eq $AssetName } | Select-Object -First 1
    if (-not $asset) { return $false }
    $url = [string]$asset.browser_download_url
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            if ($curl) {
                & $curl.Source -fsSL -A 'zeron-plus-vps-sync' $url -o $OutPath
                if ($LASTEXITCODE -ne 0) { throw "curl.exe exit $LASTEXITCODE" }
            } else {
                $wc = [Net.WebClient]::new()
                try {
                    $wc.Headers.Add('User-Agent', 'zeron-plus-vps-sync')
                    $wc.DownloadFile($url, $OutPath)
                } finally {
                    $wc.Dispose()
                }
            }
            return $true
        } catch {
            if ($attempt -eq 5) {
                throw "Failed downloading $AssetName after 5 attempts: $($_.Exception.Message)"
            }
            Start-Sleep -Seconds ($attempt * 2)
        }
    }
    return $true
}

try {
    $routes = [ordered]@{}
    $artifacts = @()

    $shaByFile = @{}
    $sumsPath = Join-Path $tmp 'SHA256SUMS.txt'
    if (Download-AssetByName 'SHA256SUMS.txt' $sumsPath) {
        foreach ($line in (Get-Content -LiteralPath $sumsPath)) {
            if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
                $shaByFile[[IO.Path]::GetFileName($Matches[2])] = $Matches[1].ToLowerInvariant()
            }
        }
    }

    if ((Download-AssetByName 'win-manifest.json' (Join-Path $winDir 'manifest.json')) -and
        (Download-AssetByName 'win-manifest.json.sig' (Join-Path $winDir 'manifest.json.sig'))) {
        Verify-Sig (Join-Path $winDir 'manifest.json') (Join-Path $winDir 'manifest.json.sig')
        Copy-Item -LiteralPath (Join-Path $winDir 'manifest.json') -Destination (Join-Path $winDir "manifest-$version.json") -Force
        Copy-Item -LiteralPath (Join-Path $winDir 'manifest.json.sig') -Destination (Join-Path $winDir "manifest-$version.json.sig") -Force
    } else {
        throw "Release $relTag is missing win-manifest.json or win-manifest.json.sig"
    }

    $hasMac = (Download-AssetByName 'mac-manifest.json' (Join-Path $macDir 'manifest.json')) -and
              (Download-AssetByName 'mac-manifest.json.sig' (Join-Path $macDir 'manifest.json.sig'))
    if ($hasMac) {
        Verify-Sig (Join-Path $macDir 'manifest.json') (Join-Path $macDir 'manifest.json.sig')
        Copy-Item -LiteralPath (Join-Path $macDir 'manifest.json') -Destination (Join-Path $macDir "manifest-$version.json") -Force
        Copy-Item -LiteralPath (Join-Path $macDir 'manifest.json.sig') -Destination (Join-Path $macDir "manifest-$version.json.sig") -Force
    } else {
        Write-Host "Note: release $relTag has no mac-manifest.json (skipping /mac sync)." -ForegroundColor Yellow
    }

    foreach ($asset in ($release.assets | Sort-Object name)) {
        $name = [string]$asset.name
        if ($name -match '^zeron-.*\.(zip|exe|dmg|tar\.gz)$') {
            $url = [string]$asset.browser_download_url
            $routes[$name] = $url
            $plat = if ($name -like '*windows*') { 'Windows x64' } elseif ($name -like '*macos*') { 'macOS arm64' } else { 'Other' }
            $artifacts += [ordered]@{
                name     = $name
                platform = $plat
                bytes    = [int64]$asset.size
                sha256   = if ($shaByFile.ContainsKey($name)) { $shaByFile[$name] } else { '' }
                url      = $url
            }
        }
    }

    $infoObj = [ordered]@{
        version           = $version
        baseVersion       = $baseVersion
        tag               = $relTag
        publishedAt       = [string]$release.published_at
        releaseUrl        = [string]$release.html_url
        pubkeyFingerprint = $fp
        artifacts         = $artifacts
    }

    $utf8NoBom = [Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllText((Join-Path $tmp 'routes.json'), ($routes | ConvertTo-Json -Depth 4), $utf8NoBom)
    [IO.File]::WriteAllText((Join-Path $tmp 'release-info.json'), ($infoObj | ConvertTo-Json -Depth 5), $utf8NoBom)

    # Ensure remote directories exist via -EncodedCommand to avoid cmd.exe pipe parsing issues.
    $mkdirCmd = "New-Item -ItemType Directory -Force -Path 'C:\zeron-releases\site','C:\zeron-releases\data\win','C:\zeron-releases\data\mac' | Out-Null"
    $mkdirEnc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($mkdirCmd))
    & ssh -o BatchMode=yes -o ConnectTimeout=10 $VpsHost "powershell -NoProfile -EncodedCommand $mkdirEnc"
    if ($LASTEXITCODE -ne 0) { throw "Remote mkdir failed on $VpsHost" }

    # Upload full built Astro site cleanly (index.html, 404.html, _astro/, assets/, favicon.svg).
    $astroItems = @(Get-ChildItem -LiteralPath $astroDist | ForEach-Object { $_.FullName })
    & scp -r -o BatchMode=yes @astroItems "${VpsHost}:C:/zeron-releases/site/"
    if ($LASTEXITCODE -ne 0) { throw "scp Astro dist failed" }

    & scp -o BatchMode=yes (Join-Path $distPlusDir 'install.ps1') (Join-Path $distPlusDir 'install.sh') "${VpsHost}:C:/zeron-releases/site/"
    if ($LASTEXITCODE -ne 0) { throw "scp installer scripts failed" }

    & scp -o BatchMode=yes (Join-Path $tmp 'routes.json') (Join-Path $tmp 'release-info.json') "${VpsHost}:C:/zeron-releases/data/"
    if ($LASTEXITCODE -ne 0) { throw "scp routes/release-info failed" }

    $winFiles = @(Get-ChildItem -File -LiteralPath $winDir | ForEach-Object { $_.FullName })
    & scp -o BatchMode=yes @winFiles "${VpsHost}:C:/zeron-releases/data/win/"
    if ($LASTEXITCODE -ne 0) { throw "scp win manifests failed" }

    if ($hasMac) {
        $macFiles = @(Get-ChildItem -File -LiteralPath $macDir | ForEach-Object { $_.FullName })
        & scp -o BatchMode=yes @macFiles "${VpsHost}:C:/zeron-releases/data/mac/"
        if ($LASTEXITCODE -ne 0) { throw "scp mac manifests failed" }
    }

    Write-Host "SYNCED_TAG=$relTag" -ForegroundColor Green
    Write-Host "SITE_URL=$PublicBaseUrl/" -ForegroundColor Green
    Write-Host "WIN_FEED=$PublicBaseUrl/win/manifest.json" -ForegroundColor Green
    if ($hasMac) {
        Write-Host "MAC_FEED=$PublicBaseUrl/mac/manifest.json" -ForegroundColor Green
    }
    Write-Host "ROUTES_COUNT=$($routes.Count)" -ForegroundColor Green
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
