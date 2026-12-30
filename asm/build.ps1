# Windows x64, NASM 2.16+ and MinGW-w64 binutils. No C or Rust objects.
[CmdletBinding()]
param([string]$ToolBin, [switch]$Snapshot)
$ErrorActionPreference = 'Stop'
if ($ToolBin) { $env:Path = "$(Resolve-Path $ToolBin);$env:Path" }
foreach ($tool in 'nasm','windres','gcc','objdump') {
    Get-Command "$tool.exe" -ErrorAction Stop | Out-Null
}
function Run-Byte([string]$option) {
    $p = Start-Process -FilePath $exe -WorkingDirectory $target -ArgumentList $option -PassThru
    if (!$p.WaitForExit(12000)) { $p.Kill(); throw "$option timed out" }
    if ($p.ExitCode -ne 0) { throw "$option failure: $($p.ExitCode)" }
    Write-Host "PASS $option"
}
Push-Location $PSScriptRoot
try {
    $target = (New-Item -ItemType Directory -Path 'target' -Force).FullName
    $exe = Join-Path $target 'eve-o-byte.exe'
    & nasm -Wall -Werror -f win64 byte.asm -o target/byte.obj
    if ($LASTEXITCODE) { throw 'NASM failed' }
    & windres -F pe-x86-64 -O coff byte.rc target/resources.obj
    if ($LASTEXITCODE) { throw 'windres failed' }
    # gcc only locates the import libraries and drives the linker, no startup code.
    & gcc -nostdlib -mwindows -s '-Wl,--entry,entry,--no-insert-timestamp,--dynamicbase,--nxcompat,--high-entropy-va' `
        target/byte.obj target/resources.obj -o $exe -ldwmapi -lgdi32 -luser32 -lkernel32
    if ($LASTEXITCODE) { throw 'Link failed' }
    $imports = @(& objdump -p $exe | ForEach-Object { if ($_ -match 'DLL Name:\s*(\S+)') { $Matches[1] } })
    if ($LASTEXITCODE -or $imports.Count -ne 4 -or ($imports -notmatch '^(dwmapi|gdi32|kernel32|user32)\.dll$')) {
        throw "Unexpected imports: $imports"
    }
    Write-Host "Windows imports: $imports"
    Run-Byte '--self-test'
    if ($Snapshot) { Run-Byte '--snapshot' }
    Write-Host "$exe ($((Get-Item $exe).Length) bytes)"
    Write-Host "SHA256: $((Get-FileHash $exe).Hash)"
} finally { Pop-Location }
