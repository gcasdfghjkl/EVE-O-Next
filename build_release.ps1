$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

Write-Host "=== [1/3] Building & testing native companion DLL (robin-rs) ===" -ForegroundColor Cyan
Push-Location (Join-Path $root "robin-rs")
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item "target\release\eve_o_preview_robin.dll" "Eve-O-Preview.Robin.dll" -Force
} finally {
    Pop-Location
}

Write-Host "=== [2/3] Building & testing single-file main app (rust) ===" -ForegroundColor Cyan
Push-Location (Join-Path $root "rust")
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$distDir = Join-Path $root "dist\rust"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$outExe = Join-Path $distDir "eve-o-next.exe"
Copy-Item (Join-Path $root "rust\target\release\eve-o-next.exe") $outExe -Force

Write-Host "=== [3/3] Running headless --self-test verification ===" -ForegroundColor Cyan
$report = & $outExe --self-test | Out-String
$code = $LASTEXITCODE
Write-Host $report
$runtimeTmp = Join-Path $distDir "Runtime"
if (Test-Path $runtimeTmp) { Remove-Item $runtimeTmp -Recurse -Force }
if ($code -ne 0) { exit $code }

$hash = (Get-FileHash $outExe -Algorithm SHA256).Hash
$sizeMb = [Math]::Round((Get-Item $outExe).Length / 1MB, 2)
Write-Host ("Done: {0} ({1} MB, SHA256={2})" -f $outExe, $sizeMb, $hash) -ForegroundColor Green
