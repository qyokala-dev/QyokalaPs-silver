[CmdletBinding()]
param(
    [string]$GameDirectory = '',
    [string]$LauncherPath = '',
    [string]$KeyringPath = '',
    [string]$OutputDirectory = '',
    [string]$Generator = '',
    [string]$IconsDir = '',
    [switch]$SkipRustBuild,
    [switch]$SkipBridgeBuild,
    [switch]$SkipZip,
    [switch]$ResetConfig
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Invoke-Tool {
    param([string]$File, [string[]]$Arguments)
    & $File @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$File failed with exit code $LASTEXITCODE" }
}

function Write-Utf8BomFile {
    param([string]$Path, [string]$Text)
    [System.IO.File]::WriteAllText($Path, $Text, [System.Text.UTF8Encoding]::new($true))
}

function Write-Utf8JsonFile {
    param([string]$Path, [object]$Value)
    $text = ($Value | ConvertTo-Json -Depth 8) + "`r`n"
    Write-Utf8BomFile -Path $Path -Text $text
}

function Find-CMake {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
        $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($vs)) {
            $bundled = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
            if (Test-Path -LiteralPath $bundled -PathType Leaf) { return $bundled }
        }
    }
    $cmd = Get-Command cmake.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $py = Get-Command python.exe -ErrorAction SilentlyContinue
    if ($py) {
        $bin = & $py.Source -c "import cmake, os; print(os.path.join(os.path.dirname(cmake.__file__), 'data', 'bin'))" 2>$null
        if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($bin)) {
            $candidate = Join-Path $bin.Trim() 'cmake.exe'
            if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
        }
    }
    throw 'cmake.exe not found. Install CMake (or Python cmake package) to build the C++ bridge.'
}

try {
    $repo = Split-Path -Parent $PSScriptRoot
    if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
        $OutputDirectory = Join-Path $repo 'dist\SilverPalace-Portable'
    }
    $OutputDirectory = [System.IO.Path]::GetFullPath($OutputDirectory)

    if (-not $SkipRustBuild) {
        Write-Host 'Building release Rust executables (qyokala-server, QyokalaLauncher)...'
        Push-Location $repo
        try {
            Invoke-Tool 'cargo' @('build', '--release', '--locked', '-p', 'qyokala-server', '-p', 'qyokala-client-tools', '--bins')
        } finally { Pop-Location }
    }

    $stagingBridge = Join-Path $repo 'build\portable-staging\bridge'
    if (-not $SkipBridgeBuild) {
        $cmake = Find-CMake
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        $hasVs = $false
        if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
            $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
            if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($vs)) { $hasVs = $true }
        }
        $source = Join-Path $repo 'client_bridge'
        if ($hasVs) {
            $build = Join-Path $source 'build'
            $configure = @('-S', $source, '-B', $build, '-A', 'x64')
            if ($Generator) { $configure += @('-G', $Generator) }
        } else {
            $gxx = Get-Command g++.exe -ErrorAction SilentlyContinue
            if (-not $gxx -or -not (Get-Command mingw32-make.exe -ErrorAction SilentlyContinue)) {
                throw 'Neither Visual Studio C++ tools nor MinGW-w64 g++/mingw32-make are available.'
            }
            $env:PATH = (Split-Path -Parent $gxx.Source) + ';' + $env:PATH
            $build = Join-Path $source 'build-mingw'
            $configure = @('-S', $source, '-B', $build)
            if ($Generator) { $configure += @('-G', $Generator) } else { $configure += @('-G', 'MinGW Makefiles') }
            $configure += '-DCMAKE_BUILD_TYPE=Release'
        }
        Write-Host 'Building C++ bridge (QyokalaConnect.exe / QyokalaClientBridge.dll)...'
        Invoke-Tool $cmake $configure
        Invoke-Tool $cmake @('--build', $build, '--config', 'Release')
        $ctest = Join-Path (Split-Path -Parent $cmake) 'ctest.exe'
        if (Test-Path -LiteralPath $ctest -PathType Leaf) {
            Invoke-Tool $ctest @('--test-dir', $build, '-C', 'Release', '--output-on-failure')
        }
        # Install to staging so running processes locking client_bridge/package are never disturbed.
        Invoke-Tool $cmake @('--install', $build, '--config', 'Release', '--prefix', $stagingBridge)
    }

    $packageBridge = Join-Path $repo 'client_bridge\package'
    foreach ($required in @(
        (Join-Path $repo 'target\release\qyokala-server.exe'),
        (Join-Path $repo 'target\release\QyokalaLauncher.exe'),
        (Join-Path $stagingBridge 'QyokalaConnect.exe'),
        (Join-Path $stagingBridge 'QyokalaClientBridge.dll')
    )) {
        if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
            throw "Missing build output: $required (run without -Skip... flags first)"
        }
    }

    $parentDir = Split-Path -Parent $OutputDirectory
    $leafName = Split-Path -Leaf $OutputDirectory
    $marker = Join-Path $parentDir (".$leafName.qyokala-portable.marker")
    $preserveDir = Join-Path $parentDir (".$leafName.preserve-backup")
    if (Test-Path -LiteralPath $preserveDir) {
        Remove-Item -LiteralPath $preserveDir -Recurse -Force
    }
    if (Test-Path -LiteralPath $OutputDirectory) {
        if ((Test-Path -LiteralPath $marker -PathType Leaf) -or $leafName -eq 'SilverPalace-Portable') {
            $running = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
                $_.ExecutablePath -and $_.ExecutablePath.StartsWith($OutputDirectory, [System.StringComparison]::OrdinalIgnoreCase)
            })
            if ($running.Count -gt 0) {
                $names = ($running | ForEach-Object { "$($_.Name)(PID $($_.ProcessId))" }) -join ', '
                throw "便携包内仍有进程正在运行，请先关闭后再打包：$names"
            }
            New-Item -ItemType Directory -Path $preserveDir -Force | Out-Null
            # Always preserve local save databases and user-edited JSON configs unless -ResetConfig is set.
            $oldState = Join-Path $OutputDirectory 'server\state'
            if (Test-Path -LiteralPath $oldState) {
                Move-Item -LiteralPath $oldState -Destination (Join-Path $preserveDir 'state') -Force
            }
            if (-not $ResetConfig) {
                foreach ($cfgName in @('config.json', 'server.json')) {
                    $oldCfg = Join-Path $OutputDirectory $cfgName
                    if (Test-Path -LiteralPath $oldCfg -PathType Leaf) {
                        Copy-Item -LiteralPath $oldCfg -Destination (Join-Path $preserveDir $cfgName) -Force
                    }
                }
            }
            Remove-Item -LiteralPath $OutputDirectory -Recurse -Force
        } else {
            throw "Refusing to overwrite unrecognized directory: $OutputDirectory"
        }
    }
    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
    Set-Content -LiteralPath $marker -Value 'owned by Build-PortablePackage.ps1' -Encoding ASCII -Force

    # 1) Executables
    Copy-Item -LiteralPath (Join-Path $repo 'target\release\qyokala-server.exe') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $repo 'target\release\QyokalaLauncher.exe') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $stagingBridge 'QyokalaConnect.exe') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $stagingBridge 'QyokalaClientBridge.dll') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $repo 'client_bridge\Qyokala.ClientBridge.ini') -Destination $OutputDirectory

    # 2) Prepared manifests/keys from existing local package when available (no resource bytes copied).
    $copiedKeys = $false
    foreach ($name in @('Qyokala.InstalledContent.tsv', 'Qyokala.ResourceKeys.tsv', 'Qyokala.ResourcePreparation.json')) {
        $src = Join-Path $packageBridge $name
        if (Test-Path -LiteralPath $src -PathType Leaf) {
            Copy-Item -LiteralPath $src -Destination $OutputDirectory
            if ($name -eq 'Qyokala.ResourceKeys.tsv') { $copiedKeys = $true }
        }
    }
    if (-not (Test-Path -LiteralPath (Join-Path $OutputDirectory 'Qyokala.InstalledContent.tsv') -PathType Leaf)) {
        Copy-Item -LiteralPath (Join-Path $stagingBridge 'Qyokala.InstalledContent.tsv') -Destination $OutputDirectory
    }

    # 3) Server runtime data (exclude local save databases / logs).
    $pkgServer = Join-Path $OutputDirectory 'server'
    New-Item -ItemType Directory -Path $pkgServer -Force | Out-Null
    foreach ($item in Get-ChildItem -LiteralPath (Join-Path $repo 'server') -Force) {
        if ($item.Name -in @('state')) { continue }
        if ($item.Extension -in @('.log', '.sqlite3', '.sqlite')) { continue }
        Copy-Item -LiteralPath $item.FullName -Destination $pkgServer -Recurse -Force
    }
    New-Item -ItemType Directory -Path (Join-Path $pkgServer 'state\rust') -Force | Out-Null

    # 4) Licenses
    Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination $OutputDirectory
    Copy-Item -LiteralPath (Join-Path $repo 'client_bridge\THIRD_PARTY_NOTICES.md') -Destination (Join-Path $OutputDirectory 'BRIDGE-THIRD_PARTY_NOTICES.md')
    $licDir = Join-Path $OutputDirectory 'licenses'
    New-Item -ItemType Directory -Path $licDir -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $stagingBridge 'licenses\MinHook.txt') -Destination $licDir -ErrorAction SilentlyContinue

    # 5) GM console icon subset (referenced by gm_catalog.json) for offline /icons/ serving.
    $iconsDir = $IconsDir
    if ([string]::IsNullOrWhiteSpace($iconsDir)) {
        foreach ($candidate in @(
            (Join-Path (Split-Path -Parent $repo) 'SilverPalaceWiki\wiki\public\icons'),
            (Join-Path $repo 'SilverPalaceWiki\wiki\public\icons')
        )) {
            if (Test-Path -LiteralPath $candidate -PathType Container) { $iconsDir = $candidate; break }
        }
    }
    $catalogPath = Join-Path $repo 'server\content\gm_catalog.json'
    $gmIconsCopied = $false
    $gmIconCount = 0
    if ((Test-Path -LiteralPath $catalogPath -PathType Leaf) -and (-not [string]::IsNullOrWhiteSpace($iconsDir)) -and (Test-Path -LiteralPath $iconsDir -PathType Container)) {
        $catalogText = [System.IO.File]::ReadAllText($catalogPath)
        $gmIconsRoot = Join-Path $OutputDirectory 'gm_icons'
        foreach ($match in [regex]::Matches($catalogText, '"/icons/([^"]+)"')) {
            $relative = $match.Groups[1].Value
            $source = Join-Path $iconsDir ($relative -replace '/', '\')
            if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { continue }
            $destination = Join-Path $gmIconsRoot ($relative -replace '/', '\')
            New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
            Copy-Item -LiteralPath $source -Destination $destination -Force
            $gmIconCount++
        }
        if ($gmIconCount -gt 0) {
            $gmIconsCopied = $true
            Write-Host "Copied $gmIconCount GM console icons into gm_icons/."
        }
    }
    if (-not $gmIconsCopied) {
        Write-Host 'GM console icons not copied (local wiki icons tree not found); the console will fall back to text placeholders.'
    }

    # 6) config.json / server.json
    if ([string]::IsNullOrWhiteSpace($GameDirectory)) {
        foreach ($candidate in @('G:\SilverPalaceGamesGlobal\Silver Palace', 'E:\SilverPalaceGamesGlobal\Silver Palace')) {
            if (Test-Path -LiteralPath (Join-Path $candidate 'SilverPalaceClient.exe') -PathType Leaf) {
                $GameDirectory = $candidate
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($LauncherPath)) {
        foreach ($candidate in @('E:\SilverPalaceLauncherGlobal', 'G:\SilverPalaceLauncherGlobal')) {
            if (Test-Path -LiteralPath $candidate -PathType Container) {
                $LauncherPath = $candidate
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($KeyringPath) -and $env:SILVERPALACE_KEYRING) {
        $KeyringPath = $env:SILVERPALACE_KEYRING
    }

    $clientConfig = [ordered]@{
        game_directory = $GameDirectory
        launcher_path = $LauncherPath
        keyring_path = $KeyringPath
        private_user_directory = ''
        launch_mode = 'game-userdir'
        allow_elevation = $false
        auto_start_server = $true
        bridge_directory = ''
        server_executable = 'qyokala-server.exe'
        server_data_directory = 'server'
        server_state_directory = 'server/state/rust'
        http_port = 31280
        gate_port = 31214
        manage_launcher_junction = $true
        prepare_mode = 'auto'
        allow_installed_fallback = (-not $copiedKeys)
    }
    Write-Utf8JsonFile -Path (Join-Path $OutputDirectory 'config.json') -Value $clientConfig

    $serverConfig = [ordered]@{
        data_directory = 'server'
        state_directory = 'server/state/rust'
        http_port = 31280
        gate_port = 31214
    }
    if ($gmIconsCopied) { $serverConfig['icons_directory'] = 'gm_icons' }
    Write-Utf8JsonFile -Path (Join-Path $OutputDirectory 'server.json') -Value $serverConfig

    # Restore preserved configs and save databases over freshly written defaults.
    if (Test-Path -LiteralPath $preserveDir) {
        foreach ($cfgName in @('config.json', 'server.json')) {
            $savedCfg = Join-Path $preserveDir $cfgName
            if (Test-Path -LiteralPath $savedCfg -PathType Leaf) {
                Copy-Item -LiteralPath $savedCfg -Destination (Join-Path $OutputDirectory $cfgName) -Force
                Write-Host "Preserved existing $cfgName (pass -ResetConfig to regenerate defaults)."
            }
        }
        $savedState = Join-Path $preserveDir 'state'
        if (Test-Path -LiteralPath $savedState) {
            foreach ($stateItem in Get-ChildItem -LiteralPath $savedState -Force) {
                Copy-Item -LiteralPath $stateItem.FullName -Destination (Join-Path $OutputDirectory 'server\state') -Recurse -Force
            }
            Write-Host 'Preserved existing server/state save databases.'
        }
        # Restored older server.json files may predate the GM console icon config.
        $serverJsonPath = Join-Path $OutputDirectory 'server.json'
        if ($gmIconsCopied -and (Test-Path -LiteralPath $serverJsonPath -PathType Leaf)) {
            $serverJson = ConvertFrom-Json ([System.IO.File]::ReadAllText($serverJsonPath))
            if (-not $serverJson.PSObject.Properties['icons_directory']) {
                $serverJson | Add-Member -NotePropertyName icons_directory -NotePropertyValue 'gm_icons'
                Write-Utf8JsonFile -Path $serverJsonPath -Value $serverJson
                Write-Host 'Added icons_directory=gm_icons to the preserved server.json.'
            }
        }
        Remove-Item -LiteralPath $preserveDir -Recurse -Force
    }

    $readme = @"
白银之城本地私服 · 便携一键启动包
====================================

一、最快使用
------------
1. 整个文件夹（或解压 SilverPalace-Portable.zip）可以放在任意位置，不要求在源码目录里运行。
   本包不包含游戏本体；游戏本体路径通过 config.json 指向你电脑上的安装目录。
2. 双击 QyokalaLauncher.exe 即可一键启动：
   - 自动读取同目录 config.json 中的游戏路径、启动器路径等；
   - 自动检查资源清单是否最新（核对文件大小/时间戳，无需每次全量哈希）；
   - 若本地服务端未运行，自动拉起同目录 qyokala-server.exe（服务端日志写入 config.json 同目录的 server.log）；
   - 通过桥接注入启动游戏（默认 game-userdir 私有目录模式，不弹 UAC）。
3. 也可以先单独双击 qyokala-server.exe 启动服务端（读取同目录 server.json，默认开启 HTTP 31280 和游戏网关 31214）。
   账号注册/管理页面：http://127.0.0.1:31280/login
   GM 管理后台：http://127.0.0.1:31280/gm
   （中英双语，免登录，自动识别游戏内在线账号；可在网页上一键发放角色/心相/启示/器物/道具、设置角色等级·天赋·命座、
   心相精炼与突破、启示精炼与结局效果、整套器物发放、按名称或 ID 搜索道具。若修改了 http_port，网址端口请同步更换。）

二、修改路径：只改 config.json
------------------------------
用记事本打开 config.json，改完保存（保持 UTF-8 编码，记事本默认即可），下次双击生效，无需重新打包：

- "game_directory"：游戏安装目录（含 SilverPalaceClient.exe 的目录），例如
    "G:\\SilverPalaceGamesGlobal\\Silver Palace"
    也兼容填游戏上级目录、SilverPalaceClient.exe 或 SilverPalaceClient-Win64-Shipping.exe 的完整路径。
    注意 JSON 里反斜杠要写成两个 \\\\，或者直接使用正斜杠 "G:/SilverPalaceGamesGlobal/Silver Palace"。
- "launcher_path"：官方启动器路径，可随意改成任意位置，支持三种写法：
    1) 启动器根目录，如 "E:\\SilverPalaceLauncherGlobal"
    2) 具体版本目录，如 "E:\\SilverPalaceLauncherGlobal\\1.2.8.2345"
    3) 完整 exe 路径，如 "E:\\SilverPalaceLauncherGlobal\\1.2.8.2345\\SilverPalaceLauncherGlobal.exe" 或外层 Launcher.exe
    程序会自动定位含 SilverPalaceLauncherGlobal.exe 与 launcher_ipc.dll 的版本目录，传给游戏环境变量 HESDK_LAUNCHER_DIR，
    并在游戏上级目录维护 LauncherSDK 目录联接（若该处已有真实文件夹而非联接，绝不删除，只走环境变量传递）。
    留空 "" 时尝试环境变量 SILVERPALACE_LAUNCHER 及常见默认位置。
- "keyring_path"：可选，私有密钥 catalog JSON 文件路径（内含 resource_aes_dynamic 数组）。
    留空 ""：使用包里已经附带的 Qyokala.ResourceKeys.tsv 和 Qyokala.InstalledContent.tsv（本包已附带可直接用）。
    填写后：当游戏 PAK 更新导致清单过期、或执行 prepare 时，自动重新生成密钥与完整清单。
    注意：含密钥清单的包请勿外发。
- "private_user_directory"：私有存档/缓存目录，默认留空使用 %LOCALAPPDATA%\\QyokalaPS\\UserData（必须在游戏安装目录外）。
- "launch_mode"：
    "game-userdir"（默认，私有目录免 UAC 启动）/ "game"（直接启动）/ "watch-official"（监听官方启动器点开始）/ "attach-official"（附加已开游戏）
- "http_port" / "gate_port"：默认 31280 / 31214。gate_port 设为 0 则仅启动 HTTP。
    修改 http_port 后启动器会自动同步 Qyokala.ClientBridge.ini，并尝试拉起对应端口的服务端。
    若 server.json 单独双击使用，端口请同步修改 server.json。
- "prepare_mode"："auto"（默认，仅清单缺失或归档变化时自动准备）/ "always" / "off"。
- "manage_launcher_junction"：是否维护 LauncherSDK 目录联接（默认 true，安全处理真实目录）。
- "display_version"：可选，登录界面"版本号"的显示文本。
    游戏包体 Version.ini 固定为 1.0.1.0（内容更新不改包体版本，官方靠热更流程刷新显示），
    本客户端离线跳过热更，默认会显示 1.0.1.0；填写如 "1.0.1.26" 让登录界面跟随资源版本，留空 "" 显示原始值。

三、服务端配置 server.json
-------------------------
单独双击 qyokala-server.exe 时读取同目录 server.json（命令行参数优先级更高）：
  data_directory：数据目录（默认 "server"，相对路径以 server.json 所在目录为准）
  state_directory：存档/账号库目录（默认 "server/state/rust"）
  http_port：HTTP 端口（默认 31280）
  gate_port：游戏网关端口（默认 31214；设为 0 表示仅 HTTP）
存档数据库保存在 server\\state\\rust\\ 下，备份存档请拷贝该目录。

四、命令行附加用法（在 cmd / PowerShell 中）
------------------------------------------
  QyokalaLauncher.exe check
      检查 JSON、游戏/启动器路径、桥接文件、内容新鲜度与服务端连接，不启动游戏（用于自检或验证新路径）。
  QyokalaLauncher.exe prepare
      只重新准备资源清单/密钥到当前目录，不启动游戏。
      - 配置了 keyring_path 时默认执行 resources（完整 PAK + 密钥）；
      - 未配置 keyring_path 时执行 installed（内置 79 个序章归档模板）。
      也可显式指定：
        QyokalaLauncher.exe prepare --resources --keyring "D:\\path\\catalog.json"
        QyokalaLauncher.exe prepare --installed
        QyokalaLauncher.exe prepare --installed --check-only
  QyokalaLauncher.exe --config "D:\\configs\\other.json"
      使用指定位置的 JSON 配置；JSON 内的相对路径以该 JSON 所在目录为基准。
  追加 --no-pause 可禁止出错时“按回车键关闭窗口”的暂停提示。

五、注意事项
------------
- 支持的游戏客户端版本为 1.0.1.1（SHA-256 已固定校验），其他版本会提示不受支持。
- 游戏运行期间请保持 QyokalaConnect 窗口（由 QyokalaLauncher 拉起）开启；关闭它会结束本次拉起的游戏进程。
- 适配器日志位于 %LOCALAPPDATA%\\QyokalaPS\\ClientBridge\\Logs；由启动器自动拉起的服务端日志在包根目录 server.log。
- 适配器支持 QYOKALA_LAUNCHER_DIR 环境变量；本启动器已根据 config.json 的 launcher_path 自动设置该变量。
"@

    Write-Utf8BomFile -Path (Join-Path $OutputDirectory '使用说明.txt') -Text $readme

    $zipPath = $OutputDirectory.TrimEnd('\', '/') + '.zip'
    if (-not $SkipZip) {
        if (Test-Path -LiteralPath $zipPath -PathType Leaf) { Remove-Item -LiteralPath $zipPath -Force }
        Write-Host "Creating zip archive: $zipPath"
        Compress-Archive -LiteralPath $OutputDirectory -DestinationPath $zipPath -CompressionLevel Optimal
    }

    Write-Host ''
    Write-Host "Portable package ready: $OutputDirectory"
    if (-not $SkipZip) {
        Write-Host "Portable zip ready:     $zipPath"
    }
    Write-Host "game_directory:  $GameDirectory"
    Write-Host "launcher_path:   $LauncherPath"
    Write-Host "bundled keys:    $copiedKeys"
    exit 0
} catch {
    Write-Error -ErrorAction Continue $_.Exception.Message
    exit 1
}
