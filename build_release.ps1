$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

Write-Host "=== [1/3] Building & testing native companion DLL (robin-rs) ===" -ForegroundColor Cyan
Push-Location (Join-Path $root "robin-rs")
try {
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item "target\release\eve_o_preview_robin.dll" "Eve-O-Preview.Robin.dll" -Force
} finally {
    Pop-Location
}

Write-Host "=== [2/3] Building & testing single-file main app (rust) ===" -ForegroundColor Cyan
Push-Location (Join-Path $root "rust")
try {
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

Write-Host "=== [3/3] Verifying and publishing release ===" -ForegroundColor Cyan
$built = Join-Path $root "rust\target\release\eve-o-next.exe"
$report = & $built --self-test | Out-String
$code = $LASTEXITCODE
Write-Host $report
if ($code -ne 0) { exit $code }
$result = $report | ConvertFrom-Json
$version = (Get-Item $built).VersionInfo.ProductVersion
if (!$result.ok -or !$version -or $result.version -ne $version) {
    throw 'Self-test or Windows version verification failed; distribution unchanged.'
}

$distDir = Join-Path $root "dist\rust"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$outExe = Join-Path $distDir "eve-o-next.exe"
$hash = (Get-FileHash $built).Hash
$oldHash = if (Test-Path $outExe) { (Get-FileHash $outExe).Hash }
if ($oldHash -and $oldHash -ne $hash) {
    $oldVersion = (Get-Item $outExe).VersionInfo.ProductVersion
    $label = if ($oldVersion -match '^\d+\.\d+\.\d+$') { "v$oldVersion" } else { 'legacy' }
    $backup = Join-Path $root ("dist\versions\{0}-{1}" -f $label, $oldHash.Substring(0,12))
    New-Item -ItemType Directory -Force -Path $backup | Out-Null
    $previous = Join-Path $backup 'eve-o-next.exe'
    if (!(Test-Path $previous)) { Copy-Item $outExe $previous }
    if ((Get-FileHash $previous).Hash -ne $oldHash) { throw 'Backup verification failed.' }
    Set-Content (Join-Path $backup 'SHA256SUMS.txt') "$oldHash  eve-o-next.exe" -Encoding ASCII
    Write-Host "Previous build: $previous"
}
if ($oldHash -ne $hash) {
    $stage = Join-Path $distDir 'eve-o-next.exe.new'
    Copy-Item $built $stage -Force
    if ((Get-FileHash $stage).Hash -ne $hash) { throw 'Staging verification failed.' }
    if ($oldHash) {
        [IO.File]::Replace($stage, $outExe, [NullString]::Value)
    } else {
        [IO.File]::Move($stage, $outExe)
    }
}
Set-Content (Join-Path $distDir 'SHA256SUMS.txt') "$hash  eve-o-next.exe" -Encoding ASCII
$sizeMb = [Math]::Round((Get-Item $outExe).Length / 1MB, 2)
Write-Host ("Done: v{0} {1} ({2} MB, SHA256={3})" -f $version, $outExe, $sizeMb, $hash) -ForegroundColor Green
