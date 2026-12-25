param(
    [string]$InstallDir = 'D:\Zeron',
    [string]$Repo = 'inanitynoupcase/zeron-bluedawn',
    [string]$Tag = '',
    [string]$ArchivePath = '',
    [string]$ExpectedSha256 = '',
    [string]$Token = '',
    [string]$GhCli = '',
    [switch]$HotSwap,
    [switch]$SkipVerify,
    [switch]$Launch
)

$ErrorActionPreference = 'Stop'
$env:GCM_INTERACTIVE = 'never'
$env:GIT_TERMINAL_PROMPT = '0'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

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

function Copy-DirClean([string]$From, [string]$To) {
    if (Test-Path -LiteralPath $To) {
        Remove-Item -LiteralPath $To -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $To | Out-Null
    robocopy $From $To /E /NFL /NDL /NJH /NJS /NP | Out-Null
    $rc = $LASTEXITCODE
    $global:LASTEXITCODE = 0
    if ($rc -ge 8) {
        throw "robocopy $From -> $To failed ($rc)"
    }
}

function Download-GitHubAsset([string]$AssetApiUrl, [string]$OutFile, [string]$BearerToken) {
    $req = [System.Net.HttpWebRequest]::Create($AssetApiUrl)
    $req.Method = 'GET'
    $req.AllowAutoRedirect = $false
    $req.UserAgent = 'zeron-standalone-installer'
    $req.Accept = 'application/octet-stream'
    $req.Headers['Authorization'] = "Bearer $BearerToken"

    $resp = $null
    $redirectUrl = $null
    try {
        $resp = [System.Net.HttpWebResponse]$req.GetResponse()
        $status = [int]$resp.StatusCode
        if ($status -eq 200) {
            $inStream = $resp.GetResponseStream()
            $outStream = [IO.File]::Create($OutFile)
            try {
                $inStream.CopyTo($outStream)
            } finally {
                $outStream.Dispose()
                $inStream.Dispose()
            }
            return
        }
        if ($status -in @(301, 302, 303, 307, 308)) {
            $redirectUrl = $resp.Headers['Location']
        } else {
            throw "Unexpected HTTP status $status downloading $AssetApiUrl"
        }
    } catch [System.Net.WebException] {
        $errResp = $_.Exception.Response
        if ($errResp -is [System.Net.HttpWebResponse]) {
            $status = [int]$errResp.StatusCode
            if ($status -in @(301, 302, 303, 307, 308)) {
                $redirectUrl = $errResp.Headers['Location']
            } else {
                $errResp.Dispose()
                throw
            }
            $errResp.Dispose()
        } else {
            throw
        }
    } finally {
        if ($resp) { $resp.Dispose() }
    }

    if (-not $redirectUrl) {
        throw "GitHub asset redirect did not include a Location header for $AssetApiUrl"
    }

    # Do NOT forward Authorization header to signed S3 / objects.githubusercontent.com URL.
    Invoke-WebRequest -UseBasicParsing -Uri $redirectUrl -OutFile $OutFile | Out-Null
}

function Resolve-GhClient([string]$ExplicitPath) {
    if ($ExplicitPath) {
        if (-not (Test-Path -LiteralPath $ExplicitPath -PathType Leaf)) {
            throw "Specified GhCli not found: $ExplicitPath"
        }
        return (Resolve-Path -LiteralPath $ExplicitPath).Path
    }
    if ($env:GH_CLI -and (Test-Path -LiteralPath $env:GH_CLI -PathType Leaf)) {
        return $env:GH_CLI
    }
    $cmdGh = Get-Command gh -ErrorAction SilentlyContinue
    if ($cmdGh) {
        return $cmdGh.Source
    }
    return $null
}

$tarExe = 'C:\Windows\system32\tar.exe'
if (-not (Test-Path -LiteralPath $tarExe -PathType Leaf)) {
    throw "Missing Windows tar.exe at $tarExe"
}

$workDir = Join-Path ([IO.Path]::GetTempPath()) "zeron-install-$(Get-Date -Format 'yyyyMMddHHmmss')-$PID"
$stageDir = Join-Path $workDir 'stage'
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

try {
    $resolvedArchive = $null
    $sumsFile = $null
    $effectiveToken = if ($Token) { $Token } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } elseif ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } else { '' }

    if ($ArchivePath) {
        if (-not (Test-Path -LiteralPath $ArchivePath -PathType Leaf)) {
            throw "Archive file not found: $ArchivePath"
        }
        $resolvedArchive = (Resolve-Path -LiteralPath $ArchivePath).Path
    } elseif ($effectiveToken) {
        $apiUrl = if ($Tag) {
            "https://api.github.com/repos/$Repo/releases/tags/$Tag"
        } else {
            "https://api.github.com/repos/$Repo/releases/latest"
        }
        $headers = @{
            Authorization = "Bearer $effectiveToken"
            Accept        = 'application/vnd.github+json'
            'User-Agent'  = 'zeron-standalone-installer'
        }
        $release = Invoke-RestMethod -UseBasicParsing -Uri $apiUrl -Headers $headers
        $archiveAsset = $release.assets | Where-Object { $_.name -like 'zeron-custom-*-win-x64.tar.gz' } | Select-Object -First 1
        if (-not $archiveAsset) {
            $archiveAsset = $release.assets | Where-Object { $_.name -like '*.tar.gz' } | Select-Object -First 1
        }
        if (-not $archiveAsset) {
            throw "No .tar.gz asset found in release '$($release.tag_name)' of $Repo"
        }
        $sumsAsset = $release.assets | Where-Object { $_.name -eq 'SHA256SUMS.txt' } | Select-Object -First 1

        $resolvedArchive = Join-Path $workDir $archiveAsset.name
        Download-GitHubAsset $archiveAsset.url $resolvedArchive $effectiveToken
        if ($sumsAsset) {
            $sumsFile = Join-Path $workDir $sumsAsset.name
            Download-GitHubAsset $sumsAsset.url $sumsFile $effectiveToken
        }
    } else {
        $ghExe = Resolve-GhClient $GhCli
        if (-not $ghExe) {
            throw "No download source available. Pass -Token <PAT> (or set `$env:GH_TOKEN), install/login gh CLI, or pass -ArchivePath <file.tar.gz>."
        }
        $dlArgs = @('release', 'download')
        if ($Tag) { $dlArgs += $Tag }
        $dlArgs += @('--repo', $Repo, '--dir', $workDir, '--pattern', '*.tar.gz', '--pattern', 'SHA256SUMS.txt')
        & $ghExe @dlArgs
        if ($LASTEXITCODE -ne 0) {
            throw "gh release download failed with exit code $LASTEXITCODE"
        }
        $archiveItem = Get-ChildItem -File -LiteralPath $workDir -Filter 'zeron-custom-*-win-x64.tar.gz' | Select-Object -First 1
        if (-not $archiveItem) {
            $archiveItem = Get-ChildItem -File -LiteralPath $workDir -Filter '*.tar.gz' | Select-Object -First 1
        }
        if (-not $archiveItem) {
            throw "Downloaded release did not contain a .tar.gz archive"
        }
        $resolvedArchive = $archiveItem.FullName
        $candidateSums = Join-Path $workDir 'SHA256SUMS.txt'
        if (Test-Path -LiteralPath $candidateSums -PathType Leaf) {
            $sumsFile = $candidateSums
        }
    }

    $archiveName = [IO.Path]::GetFileName($resolvedArchive)
    $expectedHash = $null
    if ($ExpectedSha256) {
        $expectedHash = $ExpectedSha256.Trim().ToLowerInvariant()
    } elseif ($sumsFile) {
        $lines = Get-Content -LiteralPath $sumsFile
        foreach ($line in $lines) {
            if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
                if ([IO.Path]::GetFileName($Matches[2]) -eq $archiveName) {
                    $expectedHash = $Matches[1].ToLowerInvariant()
                    break
                }
            }
        }
        if (-not $expectedHash) {
            throw "SHA256SUMS.txt did not contain an entry matching '$archiveName'"
        }
    }

    $actualHash = (Get-FileHash -LiteralPath $resolvedArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expectedHash -and $actualHash -ne $expectedHash) {
        throw "SHA256 mismatch for ${archiveName}: expected=$expectedHash actual=$actualHash"
    }

    & $tarExe -xzf $resolvedArchive -C $stageDir
    if ($LASTEXITCODE -ne 0) {
        throw "tar extraction failed with exit code $LASTEXITCODE"
    }

    $stageUiExe = Join-Path $stageDir 'zeron.exe'
    $stageLauncher = Join-Path $stageDir 'Launch-Zeron.cmd'
    $stageBetaRoot = Join-Path $stageDir 'beta'
    if (-not (Test-Path -LiteralPath $stageUiExe -PathType Leaf)) { throw "Archive missing zeron.exe" }
    if (-not (Test-Path -LiteralPath $stageLauncher -PathType Leaf)) { throw "Archive missing Launch-Zeron.cmd" }
    if (-not (Test-Path -LiteralPath $stageBetaRoot -PathType Container)) { throw "Archive missing beta/ directory" }

    $verDirs = @(Get-ChildItem -Directory -LiteralPath $stageBetaRoot | Where-Object {
        Test-Path -LiteralPath (Join-Path $_.FullName 'package-manifest.json') -PathType Leaf
    })
    if ($verDirs.Count -ne 1) {
        throw "Expected exactly 1 beta/<version> folder with package-manifest.json, found $($verDirs.Count)"
    }
    $stageVerDir = $verDirs[0].FullName
    $manifest = Get-Content -LiteralPath (Join-Path $stageVerDir 'package-manifest.json') -Raw | ConvertFrom-Json
    $version = [string]$manifest.engine_version
    if (-not $version) { $version = $verDirs[0].Name }

    $stageEngineExe = Join-Path $stageVerDir 'engine\zeron.exe'
    if (-not (Test-Path -LiteralPath $stageEngineExe -PathType Leaf)) {
        throw "Archive missing beta/$version/engine/zeron.exe"
    }

    $installFull = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
    $useHotSwap = $HotSwap.IsPresent
    if (-not $useHotSwap -and (Test-IsSelfAncestorOfDeploy $installFull)) {
        Write-Host "Running inside a descendant of $installFull; enabling -HotSwap." -ForegroundColor Yellow
        $useHotSwap = $true
    }

    $verDir = Join-Path $installFull "beta\$version"
    New-Item -ItemType Directory -Force -Path (Join-Path $verDir 'engine') | Out-Null

    if (-not $useHotSwap) {
        $running = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -and $_.ExecutablePath.StartsWith($installFull, [StringComparison]::OrdinalIgnoreCase)
        })
        foreach ($proc in $running) {
            Write-Host "Stopping running process $($proc.Name) (PID $($proc.ProcessId))..."
            Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue
        }
        if ($running.Count -gt 0) {
            $deadline = (Get-Date).AddSeconds(5)
            while ((Get-Date) -lt $deadline) {
                $still = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
                    $_.ExecutablePath -and $_.ExecutablePath.StartsWith($installFull, [StringComparison]::OrdinalIgnoreCase)
                })
                if ($still.Count -eq 0) { break }
                Start-Sleep -Milliseconds 250
            }
        }
    }

    $updateJson = Join-Path $installFull 'zeron-update.json'
    if (Test-Path -LiteralPath $updateJson) {
        Remove-Item -LiteralPath $updateJson -Force
    }

    $destUiExe = Join-Path $installFull 'zeron.exe'
    $destLauncher = Join-Path $installFull 'Launch-Zeron.cmd'
    $destEngineExe = Join-Path $verDir 'engine\zeron.exe'
    $destManifest = Join-Path $verDir 'package-manifest.json'

    if ($useHotSwap) {
        $bakDir = "$installFull-backup-$(Get-Date -Format 'yyyyMMddHHmmss')"
        New-Item -ItemType Directory -Force -Path (Join-Path $bakDir 'engine') | Out-Null

        if (Test-Path -LiteralPath $destUiExe) {
            Move-Item -LiteralPath $destUiExe -Destination (Join-Path $bakDir 'zeron.exe')
        }
        Move-Item -LiteralPath $stageUiExe -Destination $destUiExe

        if (Test-Path -LiteralPath $destEngineExe) {
            Move-Item -LiteralPath $destEngineExe -Destination (Join-Path $bakDir 'engine\zeron.exe')
        }
        Move-Item -LiteralPath $stageEngineExe -Destination $destEngineExe

        foreach ($sub in @('ui', 'plugins-builtin')) {
            $dst = Join-Path $verDir $sub
            $src = Join-Path $stageVerDir $sub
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

        if (Test-Path -LiteralPath $destManifest) {
            Move-Item -LiteralPath $destManifest -Destination (Join-Path $bakDir 'package-manifest.json')
        }
        Move-Item -LiteralPath (Join-Path $stageVerDir 'package-manifest.json') -Destination $destManifest
        Copy-Item -LiteralPath $stageLauncher -Destination $destLauncher -Force
        Write-Host "Hot-swapped cleanly; previous files backed up at $bakDir" -ForegroundColor DarkGray
    } else {
        Copy-Item -LiteralPath $stageUiExe -Destination $destUiExe -Force
        Copy-Item -LiteralPath $stageLauncher -Destination $destLauncher -Force
        Copy-DirClean $stageVerDir $verDir
    }

    # Prune older beta/<other> folders not currently executing.
    $betaRoot = Join-Path $installFull 'beta'
    $livePaths = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $_.ExecutablePath } | ForEach-Object { $_.ExecutablePath })
    Get-ChildItem -Directory -LiteralPath $betaRoot | Where-Object { $_.Name -ne $version } | ForEach-Object {
        $oldPrefix = $_.FullName.TrimEnd('\') + '\'
        $inUse = $livePaths | Where-Object { $_.StartsWith($oldPrefix, [StringComparison]::OrdinalIgnoreCase) }
        if (-not $inUse) {
            Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    if (-not $SkipVerify) {
        $verifyProc = Start-Process -FilePath $destUiExe -ArgumentList '--verify-package' -Wait -PassThru -NoNewWindow
        if ($verifyProc.ExitCode -ne 0) {
            throw "Installed package verification failed (--verify-package exit code $($verifyProc.ExitCode))"
        }
    }

    $uiSha = (Get-FileHash -LiteralPath $destUiExe -Algorithm SHA256).Hash.ToLowerInvariant()
    $engineSha = (Get-FileHash -LiteralPath $destEngineExe -Algorithm SHA256).Hash.ToLowerInvariant()

    Write-Output "VERSION=$version"
    Write-Output "INSTALL_DIR=$installFull"
    Write-Output "UI_SHA256=$uiSha"
    Write-Output "ENGINE_SHA256=$engineSha"
    if ($expectedHash) {
        Write-Output "ARCHIVE_SHA256=$actualHash"
    }
    Write-Output "VERIFY_PACKAGE=$(if ($SkipVerify) { 'SKIPPED' } else { 'OK' })"
    if ($useHotSwap) {
        Write-Output "RESTART_REQUIRED=true"
    } elseif ($Launch) {
        Start-Process -FilePath $destLauncher -WorkingDirectory $installFull | Out-Null
        Write-Output "LAUNCHED=true"
    }
} finally {
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
