$ErrorActionPreference='Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $install = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($install) {
            $shell = Join-Path $install 'Common7\Tools\Launch-VsDevShell.ps1'
            if (Test-Path -LiteralPath $shell) { & $shell -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null }
        }
    }
    $env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'ID3Genius\target'
    $env:CARGO_BUILD_JOBS = 5
    if (!(Test-Path -LiteralPath 'node_modules\.bin\tsc.cmd')) {
        npm.cmd ci --no-audit --no-fund
        if ($LASTEXITCODE) { throw 'npm ci failed' }
    }
    npm.cmd run build
    if ($LASTEXITCODE) { throw 'UI build failed' }
    Push-Location -LiteralPath 'src-tauri'
    try {
        cargo test --locked --release
        if ($LASTEXITCODE) { throw 'Rust tests failed' }
        cargo build --locked --release --features custom-protocol
        if ($LASTEXITCODE) { throw 'Rust build failed' }
    } finally { Pop-Location }
    $release = New-Item -ItemType Directory -Force -Path 'release'
    $version = (Get-Content -Raw -Encoding utf8 -LiteralPath 'package.json' | ConvertFrom-Json).version
    $dest = Join-Path $release.FullName "ID3Genius-$version-x64.exe"
    $tmp = "$dest.tmp"
    try {
        Copy-Item -Force -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'release\id3genius.exe') -Destination $tmp
        Move-Item -Force -LiteralPath $tmp -Destination $dest
    } catch {
        if (Test-Path -LiteralPath $tmp) { Remove-Item -Force -LiteralPath $tmp -ErrorAction SilentlyContinue }
        throw
    }
    Get-FileHash -Algorithm SHA256 -LiteralPath $dest
} finally {
    Pop-Location
}
