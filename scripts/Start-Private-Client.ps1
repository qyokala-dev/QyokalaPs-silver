[CmdletBinding()]
param(
    [string]$GameDirectory,
    [string]$LauncherDirectory,
    [string]$PrivateUserDirectory,
    [switch]$CheckOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Test-Backend {
    try {
        $reply = Invoke-WebRequest -UseBasicParsing -TimeoutSec 2 -Uri 'http://127.0.0.1:31280/health'
        return $reply.StatusCode -eq 200
    } catch {
        return $false
    }
}

function Find-LauncherVersionDirectory {
    param([string]$Root)
    if ([string]::IsNullOrWhiteSpace($Root) -or -not (Test-Path -LiteralPath $Root -PathType Container)) { return $null }
    $rootItem = Get-Item -LiteralPath $Root
    $candidates = @($rootItem) + @(Get-ChildItem -LiteralPath $Root -Directory -ErrorAction SilentlyContinue)
    foreach ($candidate in $candidates) {
        $exe = Join-Path $candidate.FullName 'SilverPalaceLauncherGlobal.exe'
        $ipc = Join-Path $candidate.FullName 'launcher_ipc.dll'
        if ((Test-Path -LiteralPath $exe -PathType Leaf) -and (Test-Path -LiteralPath $ipc -PathType Leaf)) {
            return $candidate.FullName
        }
    }
    return $null
}

function Repair-InstalledContent {
    param([string]$Install, [string]$Manifest)
    if (-not (Test-Path -LiteralPath $Manifest -PathType Leaf)) { return $false }
    $epoch = [DateTimeOffset]::new(1601, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('# Existing installed archives in base/cache/update order; no resource copies.')
    $lines.Add('# Refreshed against the current install: size, SHA-256 and last-write time per archive.')
    $dropped = 0
    $refreshed = 0
    $kept = 0
    foreach ($line in [System.IO.File]::ReadAllLines($Manifest)) {
        if ([string]::IsNullOrWhiteSpace($line) -or $line.StartsWith('#')) { continue }
        $fields = $line.Split("`t")
        if ($fields.Length -lt 3) { continue }
        $relative = $fields[0]
        $path = Join-Path $Install ($relative -replace '/', '\')
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            # The launcher removed this patch archive; it must not stay in the
            # manifest because the bridge validates every row against the disk.
            $dropped++
            continue
        }
        $info = Get-Item -LiteralPath $path
        $stamp = ([DateTimeOffset]$info.LastWriteTimeUtc - $epoch).Ticks
        $recorded = 0
        if ($fields.Length -ge 4) { [void][int64]::TryParse($fields[3], [ref]$recorded) }
        if ($recorded -eq $stamp -and $fields[1] -eq [string]$info.Length) {
            $kept++
            $lines.Add($line)
            continue
        }
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        $lines.Add($relative + "`t" + $info.Length + "`t" + $hash + "`t" + $stamp)
        $refreshed++
    }
    if ($dropped -eq 0 -and $refreshed -eq 0) { return $false }
    $temporary = $Manifest + '.new'
    [System.IO.File]::WriteAllLines($temporary, $lines)
    Move-Item -LiteralPath $temporary -Destination $Manifest -Force
    # Keep the preparation report aligned with the manifest so the portable
    # package does not report a row count mismatch.
    $report = Join-Path (Split-Path -Parent $Manifest) 'Qyokala.ResourcePreparation.json'
    if (Test-Path -LiteralPath $report -PathType Leaf) {
        $document = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
        $entries = @()
        foreach ($entry in $lines) {
            if ($entry.StartsWith('#')) { continue }
            $fields = $entry.Split("`t")
            if ($fields.Length -lt 4) { continue }
            $entries += [ordered]@{
                relative = $fields[0]
                size = [int64]$fields[1]
                sha256 = $fields[2]
                last_write_filetime = [int64]$fields[3]
            }
        }
        $document.archives = $entries.Count
        $document.source_files = $entries
        [System.IO.File]::WriteAllText($report, ($document | ConvertTo-Json -Depth 6))
    }
    Write-Host ('Installed content refreshed: dropped ' + $dropped + ' removed archives, rehashed ' + $refreshed + ' changed archives, kept ' + $kept + '.')
    return $true
}

try {
    $repo = Split-Path -Parent $PSScriptRoot
    $package = Join-Path $repo 'client_bridge\package'
    foreach ($name in @('QyokalaConnect.exe', 'QyokalaClientBridge.dll', 'Qyokala.ClientBridge.ini', 'Qyokala.InstalledContent.tsv')) {
        if (-not (Test-Path -LiteralPath (Join-Path $package $name) -PathType Leaf)) {
            throw ('Missing ' + $name + '. Run Build-ClientBridge.cmd and Prepare-ClientContent.cmd resources first.')
        }
    }

    if ([string]::IsNullOrWhiteSpace($GameDirectory)) {
        $GameDirectory = $env:SILVERPALACE_GAME
    }
    if ([string]::IsNullOrWhiteSpace($GameDirectory)) {
        foreach ($candidate in @('G:\SilverPalaceGamesGlobal\Silver Palace', 'E:\SilverPalaceGamesGlobal\Silver Palace')) {
            if (Test-Path -LiteralPath (Join-Path $candidate 'SilverPalaceClient.exe') -PathType Leaf) {
                $GameDirectory = $candidate
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($GameDirectory)) {
        $GameDirectory = Read-Host 'Installation directory containing SilverPalaceClient.exe'
    }
    $GameDirectory = $GameDirectory.Trim().Trim('"')
    if ([string]::IsNullOrWhiteSpace($GameDirectory)) { throw 'Game installation directory is required.' }
    $install = (Resolve-Path -LiteralPath $GameDirectory).Path
    $executable = Join-Path $install 'SilverPalace\Binaries\Win64\SilverPalaceClient-Win64-Shipping.exe'
    if (-not (Test-Path -LiteralPath $executable -PathType Leaf)) {
        throw 'The selected folder is not the supported Silver Palace installation root.'
    }

    # The bridge refuses to install its hooks when the prepared manifest no
    # longer matches the install, so refresh the manifest before launching.
    [void](Repair-InstalledContent -Install $install -Manifest (Join-Path $package 'Qyokala.InstalledContent.tsv'))

    if ([string]::IsNullOrWhiteSpace($LauncherDirectory)) {
        $LauncherDirectory = $env:SILVERPALACE_LAUNCHER
    }
    if ([string]::IsNullOrWhiteSpace($LauncherDirectory)) {
        foreach ($candidate in @('E:\SilverPalaceLauncherGlobal', (Join-Path (Split-Path -Parent $install) 'SilverPalaceLauncherGlobal'))) {
            if (Test-Path -LiteralPath $candidate -PathType Container) {
                $LauncherDirectory = $candidate
                break
            }
        }
    }
    $launcherVersion = Find-LauncherVersionDirectory $LauncherDirectory
    if ($launcherVersion) {
        $sibling = Join-Path (Split-Path -Parent $install) 'LauncherSDK'
        $existing = $null
        if (Test-Path -LiteralPath $sibling) { $existing = (Get-Item -LiteralPath $sibling).Target }
        if ($existing -ne $launcherVersion) {
            if (Test-Path -LiteralPath $sibling) { Remove-Item -LiteralPath $sibling -Force -Recurse -ErrorAction SilentlyContinue }
            if (-not (Test-Path -LiteralPath $sibling)) {
                New-Item -ItemType Junction -Path $sibling -Target $launcherVersion | Out-Null
            }
        }
        Write-Host ('Launcher directory: ' + $launcherVersion)
    } else {
        Write-Host 'Warning: official launcher directory was not found; --game-userdir may fail.'
    }

    if ([string]::IsNullOrWhiteSpace($PrivateUserDirectory)) {
        $PrivateUserDirectory = $env:SILVERPALACE_USERDIR
    }
    if ([string]::IsNullOrWhiteSpace($PrivateUserDirectory)) {
        $PrivateUserDirectory = Join-Path $env:LOCALAPPDATA 'QyokalaPS\UserData'
    }
    New-Item -ItemType Directory -Path $PrivateUserDirectory -Force | Out-Null

    if (-not (Test-Backend)) {
        $server = Join-Path $repo 'target\release\qyokala-server.exe'
        if (-not (Test-Path -LiteralPath $server -PathType Leaf)) {
            throw 'Backend is not running and target\release\qyokala-server.exe is missing. Run cargo build --workspace --release --locked -p qyokala-server.'
        }
        Write-Host 'Starting local backend on 127.0.0.1:31280 (HTTP) and 31214 (game gateway)...'
        Start-Process -FilePath $server -ArgumentList '--data', 'server', '--http-port', '31280', '--experimental-gate-port', '31214' -WorkingDirectory $repo -WindowStyle Minimized | Out-Null
        $ready = $false
        for ($attempt = 0; $attempt -lt 30; $attempt++) {
            Start-Sleep -Milliseconds 500
            if (Test-Backend) { $ready = $true; break }
        }
        if (-not $ready) { throw 'The local backend did not become ready on http://127.0.0.1:31280/health.' }
    }
    Write-Host 'Backend ready: http://127.0.0.1:31280/health'

    $connector = Join-Path $package 'QyokalaConnect.exe'
    & $connector --check $executable
    if ($LASTEXITCODE -ne 0) { throw 'Client/backend check failed. Read the connector message above.' }
    if ($CheckOnly) {
        Write-Host 'Check complete. No game process was launched or attached.'
        exit 0
    }

    Write-Host 'Launching the game through the official wrapper with a private user directory...'
    Write-Host 'Account page: http://127.0.0.1:31280/login'
    & $connector --game-userdir $executable $PrivateUserDirectory
    if ($LASTEXITCODE -ne 0) { throw 'Client connection failed. Read the connector message and adapter log.' }
    exit 0
} catch {
    Write-Error -ErrorAction Continue $_.Exception.Message
    exit 1
}
