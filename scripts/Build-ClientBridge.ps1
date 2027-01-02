[CmdletBinding()]
param([string]$Generator)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Invoke-BuildTool {
    param([string]$Tool, [string[]]$ToolArguments)
    & $Tool @ToolArguments
    if ($LASTEXITCODE -ne 0) { throw ('Build tool failed with exit code ' + $LASTEXITCODE) }
}

try {
    $repo = Split-Path -Parent $PSScriptRoot
    $source = Join-Path $repo 'client_bridge'
    $package = Join-Path $source 'package'
    $cmake = $null
    $build = $null
    $useVisualStudio = $false
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
        $visualStudio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($visualStudio)) {
            $bundledCmake = Join-Path $visualStudio 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
            if (Test-Path -LiteralPath $bundledCmake -PathType Leaf) {
                $cmake = $bundledCmake
                $useVisualStudio = $true
            }
        }
    }
    if (-not $cmake) {
        $cmakeCommand = Get-Command cmake.exe -ErrorAction SilentlyContinue
        if ($cmakeCommand) { $cmake = $cmakeCommand.Source }
    }
    if (-not $cmake) {
        $python = Get-Command python.exe -ErrorAction SilentlyContinue
        if ($python) {
            $binDirectory = & $python.Source -c "import cmake, os; print(os.path.join(os.path.dirname(cmake.__file__), 'data', 'bin'))" 2>$null
            if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($binDirectory)) {
                $candidate = Join-Path $binDirectory.Trim() 'cmake.exe'
                if (Test-Path -LiteralPath $candidate -PathType Leaf) { $cmake = $candidate }
            }
        }
    }
    if (-not $cmake) {
        throw 'Install Visual Studio C++ x64 build tools and CMake, or MinGW-w64 g++ plus the Python cmake package.'
    }
    if (-not $useVisualStudio) {
        $gxx = Get-Command g++.exe -ErrorAction SilentlyContinue
        if (-not $gxx -or -not (Get-Command mingw32-make.exe -ErrorAction SilentlyContinue)) {
            throw 'MinGW-w64 g++ and mingw32-make are required when Visual Studio C++ tools are absent.'
        }
        # Ensure cc1plus resolves MinGW DLLs from its own bin directory first (avoids 0xC0000139 entrypoint conflicts).
        $env:PATH = (Split-Path -Parent $gxx.Source) + ';' + $env:PATH
        if (-not $Generator) { $Generator = 'MinGW Makefiles' }
        $build = Join-Path $source 'build-mingw'
    } else {
        $build = Join-Path $source 'build'
    }
    $ctest = Join-Path (Split-Path -Parent $cmake) 'ctest.exe'
    if (-not (Test-Path -LiteralPath $ctest -PathType Leaf)) { throw 'CTest was not found beside CMake.' }
    if ($useVisualStudio -and ($Generator -notmatch 'MinGW|Ninja')) {
        $configure = @('-S', $source, '-B', $build, '-A', 'x64')
    } else {
        $configure = @('-S', $source, '-B', $build)
    }
    if ($Generator) { $configure += @('-G', $Generator) }
    if (-not $useVisualStudio) { $configure += @('-DCMAKE_BUILD_TYPE=Release') }
    Invoke-BuildTool $cmake $configure
    Invoke-BuildTool $cmake @('--build', $build, '--config', 'Release')
    Invoke-BuildTool $ctest @('--test-dir', $build, '-C', 'Release', '--output-on-failure')
    Invoke-BuildTool $cmake @('--install', $build, '--config', 'Release', '--prefix', $package)
    Write-Host ('Client package ready: ' + $package)
    Write-Host 'Start the backend and official launcher, then run Start-Private-Client.cmd.'
    exit 0
} catch {
    Write-Error -ErrorAction Continue $_.Exception.Message
    exit 1
}
