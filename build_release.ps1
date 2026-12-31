param(
    [string]$SigningThumbprint = $env:EVE_O_NEXT_SIGNING_THUMBPRINT
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$distDir = Join-Path $root "dist\rust"
$outExe = Join-Path $distDir "eve-o-next.exe"
$signer = $null
if ($SigningThumbprint) {
    if ($SigningThumbprint -notmatch '^[0-9a-fA-F]{40}$') { throw 'Invalid signing certificate thumbprint.' }
    $signer = Get-Item -LiteralPath "Cert:\CurrentUser\My\$SigningThumbprint"
    $now = Get-Date
    if (!$signer.HasPrivateKey -or $now -lt $signer.NotBefore -or $now -ge $signer.NotAfter -or
        '1.3.6.1.5.5.7.3.3' -notin $signer.EnhancedKeyUsageList.ObjectId) {
        throw 'A current code-signing certificate with a private key is required.'
    }
} elseif ((Test-Path $outExe) -and (Get-AuthenticodeSignature $outExe).SignerCertificate) {
    throw 'Refusing to replace a signed release with an unsigned build. Supply -SigningThumbprint or move the signed release first.'
}

function Assert-ReleaseSignature($path, $certificate) {
    $sig = Get-AuthenticodeSignature -LiteralPath $path
    # Windows PowerShell reports CERT_E_UNTRUSTEDROOT as UnknownError. Allow only
    # that specific chain error for an explicitly selected self-signed identity.
    $untrustedRoot = $certificate.Subject -eq $certificate.Issuer -and
        $sig.Status -eq 'UnknownError' -and
        $sig.StatusMessage -eq [ComponentModel.Win32Exception]::new(0x800B0109).Message
    if ($sig.SignatureType -ne 'Authenticode' -or $sig.SignerCertificate.Thumbprint -ne $certificate.Thumbprint -or
        ($sig.Status -ne 'Valid' -and !$untrustedRoot)) {
        throw "Authenticode verification failed: $($sig.Status) $($sig.StatusMessage)"
    }
    if ($untrustedRoot) { Write-Warning 'Self-signed Authenticode signature; publisher is not publicly trusted.' }
    Write-Host "Signer: $($certificate.Subject) ($($certificate.Thumbprint))"
}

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
if ($signer) {
    # Do not modify Cargo's cached output or sign it twice on incremental builds.
    $signedDir = Join-Path $root 'rust\target\signed'
    New-Item -ItemType Directory -Force -Path $signedDir | Out-Null
    $signedExe = Join-Path $signedDir 'eve-o-next.exe'
    Copy-Item $built $signedExe -Force
    Set-AuthenticodeSignature -LiteralPath $signedExe -Certificate $signer -HashAlgorithm SHA256 -IncludeChain Signer | Out-Null
    Assert-ReleaseSignature $signedExe $signer
    $built = $signedExe
}
$report = & $built --self-test | Out-String
$code = $LASTEXITCODE
Write-Host $report
if ($code -ne 0) { exit $code }
$result = $report | ConvertFrom-Json
$info = (Get-Item $built).VersionInfo
$version = $info.ProductVersion
if (!$result.ok -or !$version -or $result.version -ne $version -or $info.FileVersion -ne $version -or
    $info.CompanyName -ne $result.author -or !$info.LegalCopyright -or $info.OriginalFilename -ne 'eve-o-next.exe') {
    throw 'Self-test or Windows version verification failed; distribution unchanged.'
}

New-Item -ItemType Directory -Force -Path $distDir | Out-Null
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
