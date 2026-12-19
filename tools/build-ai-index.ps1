# 构建 ai-index 可执行文件并放到 tools\bin；改动 tools\ai-index\src 后重跑
$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot 'ai-index/Cargo.toml'
cargo build --release --locked --manifest-path $manifest
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$release = Join-Path $PSScriptRoot 'ai-index/target/release'
$exe = if ($env:OS -eq 'Windows_NT') { 'ai-index.exe' } else { 'ai-index' }
$built = Join-Path $release $exe
if (-not (Test-Path -LiteralPath $built)) { throw "未找到构建产物：$built" }
$bin = Join-Path $PSScriptRoot 'bin'
New-Item -ItemType Directory -Force -Path $bin | Out-Null
$target = Join-Path $bin $exe
Copy-Item -LiteralPath $built -Destination $target -Force
Write-Output "ai-index -> $target"
