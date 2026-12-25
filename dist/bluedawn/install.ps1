param(
    [string]$InstallDir = '',
    [string]$BaseUrl = 'https://zeron.bluedawn.cloud',
    [switch]$Launch,
    [switch]$SkipVerify,
    [switch]$NoShortcuts
)

$ErrorActionPreference = 'Stop'

$UpdatePubKey = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIdcJw0wwQMef++A5anyiVE/+6vl0JbZD7F6lbjeyQbS zeron-bluedawn-update'
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{AD5DEC34-E254-467B-8F24-8127EBAF4DA6}_is1'
$BaseUrl = $BaseUrl.TrimEnd('/')
$FeedUrl = "$BaseUrl/win"

function Get-HostArch {
    $raw = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    switch ($raw.ToUpperInvariant()) {
        'AMD64' { return 'x86_64' }
        default { throw "Unsupported Windows architecture '$raw'. Prebuilt binaries currently support Windows x64 (x86_64) only." }
    }
}

function Find-SshKeygen {
    $sysRoot = if ($env:SystemRoot) { $env:SystemRoot } else { 'C:\Windows' }
    $builtin = Join-Path $sysRoot 'System32\OpenSSH\ssh-keygen.exe'
    if (Test-Path -LiteralPath $builtin -PathType Leaf) { return $builtin }
    $cmd = Get-Command ssh-keygen.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    throw "OpenSSH ssh-keygen.exe not found. Enable Windows Optional Feature 'OpenSSH Client' to verify update signatures."
}

function Test-Ed25519Signature([string]$FilePath, [string]$SigPath, [string]$PubKey) {
    $keygen = Find-SshKeygen
    $tmpSigners = Join-Path ([IO.Path]::GetTempPath()) "zeron-signers-$PID-$(Get-Random)"
    [IO.File]::WriteAllBytes($tmpSigners, [Text.Encoding]::UTF8.GetBytes("zeron-update namespaces=`"zeron-update`" $PubKey`n"))
    try {
        $cmdLine = "`"`"$keygen`" -Y verify -f `"$tmpSigners`" -I zeron-update -n zeron-update -s `"$SigPath`" < `"$FilePath`"`""
        $out = cmd /c $cmdLine 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "Manifest Ed25519 signature verification failed: $out"
        }
    } finally {
        Remove-Item -LiteralPath $tmpSigners -Force -ErrorAction SilentlyContinue
    }
}

function Download-RawFile([string]$Url, [string]$OutPath) {
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            if ($curl) {
                & $curl.Source -fsSL -H 'Cache-Control: no-cache' -A 'zeron-bluedawn-installer' $Url -o $OutPath
                if ($LASTEXITCODE -ne 0) { throw "curl exit $LASTEXITCODE" }
            } else {
                $wc = [Net.WebClient]::new()
                try {
                    $wc.Headers.Add('Cache-Control', 'no-cache')
                    $wc.Headers.Add('User-Agent', 'zeron-bluedawn-installer')
                    $wc.DownloadFile($Url, $OutPath)
                } finally {
                    $wc.Dispose()
                }
            }
            return
        } catch {
            if ($attempt -eq 5) {
                throw "Failed downloading $Url after 5 attempts: $($_.Exception.Message)"
            }
            Start-Sleep -Seconds ($attempt * 2)
        }
    }
}

function Resolve-TargetInstallDir([string]$Explicit) {
    if ($Explicit) {
        return [IO.Path]::GetFullPath($Explicit).TrimEnd('\')
    }
    $procs = @(Get-CimInstance Win32_Process -Filter "Name='zeron.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and ($_.ExecutablePath -notmatch '\\beta\\[^\\]+\\engine\\zeron\.exe$')
    })
    if ($procs.Count -gt 0) {
        $detected = [IO.Path]::GetDirectoryName($procs[0].ExecutablePath).TrimEnd('\')
        if ($detected -and (Test-Path -LiteralPath $detected -PathType Container)) {
            Write-Host "Detected running Zeron at $detected" -ForegroundColor DarkGray
            return $detected
        }
    }
    if (Test-Path -LiteralPath $UninstallKey) {
        $loc = (Get-ItemProperty -LiteralPath $UninstallKey -Name 'InstallLocation' -ErrorAction SilentlyContinue).InstallLocation
        if ($loc) {
            $locClean = [IO.Path]::GetFullPath($loc).TrimEnd('\')
            if (Test-Path -LiteralPath $locClean -PathType Container) {
                Write-Host "Detected existing Zeron install at $locClean" -ForegroundColor DarkGray
                return $locClean
            }
        }
    }
    return (Join-Path $env:LOCALAPPDATA 'Programs\Zeron')
}

function Set-ShortcutsAndProtocol([string]$Dir, [string]$Version) {
    $exe = Join-Path $Dir 'zeron.exe'
    $startMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    if (Test-Path -LiteralPath $startMenuDir -PathType Container) {
        $lnkPath = Join-Path $startMenuDir 'Zeron.lnk'
        $shell = New-Object -ComObject WScript.Shell
        $sc = $shell.CreateShortcut($lnkPath)
        $sc.TargetPath = $exe
        $sc.WorkingDirectory = $Dir
        $sc.IconLocation = "$exe,0"
        $sc.Save()
    }
    $protoBase = 'HKCU:\Software\Classes\zeron'
    New-Item -Path $protoBase -Force | Out-Null
    Set-ItemProperty -Path $protoBase -Name '(default)' -Value 'URL:Zeron'
    Set-ItemProperty -Path $protoBase -Name 'URL Protocol' -Value ''
    New-Item -Path "$protoBase\DefaultIcon" -Force | Out-Null
    Set-ItemProperty -Path "$protoBase\DefaultIcon" -Name '(default)' -Value "`"$exe`",0"
    New-Item -Path "$protoBase\shell\open\command" -Force | Out-Null
    Set-ItemProperty -Path "$protoBase\shell\open\command" -Name '(default)' -Value "`"$exe`" `"%1`""
    if (Test-Path -LiteralPath $UninstallKey) {
        $loc = (Get-ItemProperty -LiteralPath $UninstallKey -Name 'InstallLocation' -ErrorAction SilentlyContinue).InstallLocation
        if ($loc -and ([IO.Path]::GetFullPath($loc).TrimEnd('\') -ieq $Dir)) {
            Set-ItemProperty -Path $UninstallKey -Name 'DisplayVersion' -Value $Version -ErrorAction SilentlyContinue
        }
    }
}

$arch = Get-HostArch
$targetDir = Resolve-TargetInstallDir $InstallDir
$workDir = Join-Path ([IO.Path]::GetTempPath()) "zeron-bluedawn-$(Get-Date -Format 'yyyyMMddHHmmss')-$PID"
$unpackDir = Join-Path $workDir 'unpack'
New-Item -ItemType Directory -Force -Path $unpackDir | Out-Null

try {
    Write-Host "==> Checking latest Zeron BlueDawn release ($FeedUrl)" -ForegroundColor Cyan
    $manifestPath = Join-Path $workDir 'manifest.json'
    $sigPath = Join-Path $workDir 'manifest.json.sig'
    Download-RawFile "$FeedUrl/manifest.json" $manifestPath
    Download-RawFile "$FeedUrl/manifest.json.sig" $sigPath

    Write-Host "==> Verifying Ed25519 manifest signature" -ForegroundColor Cyan
    Test-Ed25519Signature $manifestPath $sigPath $UpdatePubKey

    $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $version = ([string]$manifest.version).Trim()
    if (-not $version -or $version -notmatch '^\d+\.\d+\.\d+(?:\.\d+)?(?:-beta\.\d+)?$') {
        throw "Invalid version in manifest: '$version'"
    }
    $zipName = "zeron-$version-windows-$arch.zip"
    $metaProp = $manifest.files.PSObject.Properties[$zipName]
    if (-not $metaProp -or -not $metaProp.Value.sha256) {
        throw "Manifest does not contain SHA-256 checksum for $zipName"
    }
    $expectedSha = ([string]$metaProp.Value.sha256).Trim().ToLowerInvariant()
    if ($expectedSha -notmatch '^[0-9a-f]{64}$') {
        throw "Malformed SHA-256 checksum in manifest for $zipName"
    }

    $zipPath = Join-Path $workDir $zipName
    Write-Host "==> Downloading $zipName" -ForegroundColor Cyan
    Download-RawFile "$FeedUrl/$zipName" $zipPath

    $actualSha = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualSha -ne $expectedSha) {
        throw "SHA-256 mismatch for ${zipName}: expected=$expectedSha actual=$actualSha"
    }
    Write-Host "    SHA-256 verified: $actualSha" -ForegroundColor Green

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $unpackDir)

    $stageUiExe = Join-Path $unpackDir 'zeron.exe'
    $stageVerDir = Join-Path $unpackDir "beta\$version"
    if (-not (Test-Path -LiteralPath $stageUiExe -PathType Leaf)) { throw "Package missing zeron.exe" }
    if (-not (Test-Path -LiteralPath (Join-Path $stageVerDir 'engine\zeron.exe') -PathType Leaf)) { throw "Package missing beta/$version/engine/zeron.exe" }
    if (-not (Test-Path -LiteralPath (Join-Path $stageVerDir 'package-manifest.json') -PathType Leaf)) { throw "Package missing beta/$version/package-manifest.json" }

    New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
    $running = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$targetDir\", [StringComparison]::OrdinalIgnoreCase)
    })
    $hotSwap = ($running.Count -gt 0)

    $destUiExe = Join-Path $targetDir 'zeron.exe'
    $destBetaRoot = Join-Path $targetDir 'beta'
    $destVerDir = Join-Path $destBetaRoot $version
    New-Item -ItemType Directory -Force -Path $destBetaRoot | Out-Null

    if ($hotSwap) {
        Write-Host "==> Zeron is currently running ($($running.Count) process(es)); hot-swapping without stopping sessions" -ForegroundColor Yellow
        $bakDir = "$targetDir-backup-$(Get-Date -Format 'yyyyMMddHHmmss')"
        New-Item -ItemType Directory -Force -Path (Join-Path $bakDir 'engine') | Out-Null
        if (Test-Path -LiteralPath $destUiExe) {
            Move-Item -LiteralPath $destUiExe -Destination (Join-Path $bakDir 'zeron.exe')
        }
        Copy-Item -LiteralPath $stageUiExe -Destination $destUiExe -Force

        New-Item -ItemType Directory -Force -Path (Join-Path $destVerDir 'engine') | Out-Null
        $destEng = Join-Path $destVerDir 'engine\zeron.exe'
        if (Test-Path -LiteralPath $destEng) {
            Move-Item -LiteralPath $destEng -Destination (Join-Path $bakDir 'engine\zeron.exe')
        }
        Copy-Item -LiteralPath (Join-Path $stageVerDir 'engine\zeron.exe') -Destination $destEng -Force

        foreach ($sub in @('ui', 'plugins-builtin')) {
            $dst = Join-Path $destVerDir $sub
            $src = Join-Path $stageVerDir $sub
            if (Test-Path -LiteralPath $dst) {
                try {
                    Move-Item -LiteralPath $dst -Destination (Join-Path $bakDir $sub)
                    New-Item -ItemType Directory -Force -Path $dst | Out-Null
                    robocopy $src $dst /E /NFL /NDL /NJH /NJS /NP | Out-Null
                    $rc = $LASTEXITCODE
                    $global:LASTEXITCODE = 0
                    if ($rc -ge 8) { throw "robocopy $sub failed ($rc)" }
                } catch {
                    robocopy $src $dst /MIR /NFL /NDL /NJH /NJS /NP | Out-Null
                    $rc = $LASTEXITCODE
                    $global:LASTEXITCODE = 0
                    if ($rc -ge 8) { throw "robocopy $sub failed ($rc)" }
                }
            } else {
                New-Item -ItemType Directory -Force -Path $dst | Out-Null
                robocopy $src $dst /E /NFL /NDL /NJH /NJS /NP | Out-Null
                $rc = $LASTEXITCODE
                $global:LASTEXITCODE = 0
                if ($rc -ge 8) { throw "robocopy $sub failed ($rc)" }
            }
        }
        $destManifest = Join-Path $destVerDir 'package-manifest.json'
        if (Test-Path -LiteralPath $destManifest) {
            Move-Item -LiteralPath $destManifest -Destination (Join-Path $bakDir 'package-manifest.json')
        }
        Copy-Item -LiteralPath (Join-Path $stageVerDir 'package-manifest.json') -Destination $destManifest -Force
    } else {
        Copy-Item -LiteralPath $stageUiExe -Destination $destUiExe -Force
        if (Test-Path -LiteralPath $destVerDir) { Remove-Item -LiteralPath $destVerDir -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $destVerDir | Out-Null
        robocopy $stageVerDir $destVerDir /E /NFL /NDL /NJH /NJS /NP | Out-Null
        $rc = $LASTEXITCODE
        $global:LASTEXITCODE = 0
        if ($rc -ge 8) { throw "robocopy beta/$version failed ($rc)" }
    }

    foreach ($meta in @('LICENSE', 'THIRD_PARTY_NOTICES.md')) {
        $srcMeta = Join-Path $unpackDir $meta
        if (Test-Path -LiteralPath $srcMeta -PathType Leaf) {
            Copy-Item -LiteralPath $srcMeta -Destination (Join-Path $targetDir $meta) -Force
        }
    }
    $srcLic = Join-Path $unpackDir 'licenses'
    if (Test-Path -LiteralPath $srcLic -PathType Container) {
        robocopy $srcLic (Join-Path $targetDir 'licenses') /E /NFL /NDL /NJH /NJS /NP | Out-Null
        $global:LASTEXITCODE = 0
    }

    # Always write custom feed URL so in-app auto-updates stay on BlueDawn feed.
    $cfgJson = ([ordered]@{ releases_url = $FeedUrl } | ConvertTo-Json)
    [IO.File]::WriteAllText((Join-Path $targetDir 'zeron-update.json'), $cfgJson, [Text.UTF8Encoding]::new($false))

    # Clear legacy ZERON_AUTO_UPDATE=0 from old custom Launch-Zeron.cmd if present.
    $legacyCmd = Join-Path $targetDir 'Launch-Zeron.cmd'
    if (Test-Path -LiteralPath $legacyCmd -PathType Leaf) {
        $cmdContent = Get-Content -LiteralPath $legacyCmd -Raw
        if ($cmdContent -match '(?im)^set\s+ZERON_AUTO_UPDATE=0\r?\n?') {
            $cleaned = [regex]::Replace($cmdContent, '(?im)^set\s+ZERON_AUTO_UPDATE=0\r?\n?', '')
            [IO.File]::WriteAllText($legacyCmd, $cleaned, [Text.UTF8Encoding]::new($false))
        }
    }

    # Prune older unused beta/<ver> folders.
    $livePaths = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath } | ForEach-Object { $_.ExecutablePath })
    Get-ChildItem -Directory -LiteralPath $destBetaRoot | Where-Object { $_.Name -ne $version } | ForEach-Object {
        $oldPrefix = $_.FullName.TrimEnd('\') + '\'
        if (-not ($livePaths | Where-Object { $_.StartsWith($oldPrefix, [StringComparison]::OrdinalIgnoreCase) })) {
            Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    if (-not $NoShortcuts) {
        Set-ShortcutsAndProtocol $targetDir $version
    }

    if (-not $SkipVerify) {
        Write-Host "==> Verifying package integrity" -ForegroundColor Cyan
        $vProc = Start-Process -FilePath $destUiExe -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
        if ($vProc.ExitCode -ne 0) {
            throw "Package verification failed (--verify-package exit code $($vProc.ExitCode))"
        }
    }

    Write-Host ""
    Write-Host "Installed Zeron BlueDawn v$version -> $targetDir" -ForegroundColor Green
    Write-Host "Auto-update feed: $FeedUrl" -ForegroundColor DarkGray
    Write-Host "User data preserved: $env:LOCALAPPDATA\Zeron" -ForegroundColor DarkGray
    if ($hotSwap) {
        Write-Host "Restart Zeron when your active sessions finish to activate v$version." -ForegroundColor Yellow
    } elseif ($Launch) {
        Start-Process -FilePath $destUiExe -WorkingDirectory $targetDir | Out-Null
    } else {
        Write-Host "Launch from Start Menu ('Zeron') or: `"$destUiExe`"" -ForegroundColor Cyan
    }
} finally {
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
