# Verify a Windows release · Windows 版本校验

[English overview](../README.md) · [简体中文介绍](../README.zh-CN.md)

The v1.1.3 Windows EXE is signed with a project-specific **self-signed** Authenticode certificate. This lets you compare the signing certificate across downloads, not verify the author's legal identity. Windows can report `UnknownError` with an untrusted root. Do not install the certificate as a trusted root or disable SmartScreen.

v1.1.3 主程序使用项目专用的 **自签名** 证书。它可用于比对签名证书，不代表公共 CA 已核实作者身份。Windows 可能提示根证书不受信任。无需安装证书，也不要关闭 SmartScreen。

**Signer / 签名者:** `CN=black meow cat, O=EVE-O Next`

**Certificate SHA-256 / 证书 SHA-256:** `3685B8679F9A3B33D1C55F306292BE8772ECBAFD3F16A05EDCAB153A6CC40165`

Download `eve-o-next.exe` and `SHA256SUMS.txt` from the [same GitHub release](https://github.com/gcasdfghjkl/EVE-O-Next/releases/latest). In that folder, run these commands in Windows PowerShell. Compare the fingerprint with a trusted copy of the one above. The file checksum changes with every build; the certificate fingerprint changes only when the certificate changes.

请从同一正式版下载上述两个文件，在下载目录打开 Windows PowerShell 执行以下命令。请用可信来源保存的证书指纹进行比对。每次构建的文件哈希可能不同，证书指纹仅在更换证书时变化。

```powershell
$exe = '.\eve-o-next.exe'
$expected = ((Get-Content .\SHA256SUMS.txt -TotalCount 1) -split '\s+')[0]
if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $expected) { throw 'File checksum mismatch' }
$sig = Get-AuthenticodeSignature $exe
if (!$sig.SignerCertificate) { throw 'Missing signature' }
$sha = [Security.Cryptography.SHA256]::Create()
[BitConverter]::ToString($sha.ComputeHash($sig.SignerCertificate.RawData)).Replace('-', '')
$sig | Format-List Status, StatusMessage
(Get-Item $exe).VersionInfo | Format-List FileVersion, ProductVersion, CompanyName
```

If either value differs or the signature reports `HashMismatch`, do not run the file. An untrusted chain is not a valid public trust verdict. / 文件哈希或证书指纹不一致，或出现 `HashMismatch` 时，请勿运行该文件。证书链不受信任不等于通过公开信任验证。

## Maintainers · 构建者

By default `build_release.ps1` creates an unsigned build. To sign a release, explicitly choose a code signing certificate with a private key in `Cert:\CurrentUser\My` using its Windows thumbprint. The script signs a copy of the EXE, verifies it, runs the self-test, then hashes the signed file. It refuses to overwrite a signed distribution with an unsigned one. No private key is included in the repository.

默认构建不签名。发布时请选择当前用户个人证书库中带私钥的代码签名证书，使用其 Windows 指纹（不是上面的 SHA-256 值）。脚本对程序副本签名并验证，运行自检后再计算校验值。为防误覆盖，不会用无签名构建替换已签名的程序。

```powershell
Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Format-Table Subject, Thumbprint, NotAfter
$id = Read-Host 'Windows certificate thumbprint'
powershell -NoProfile -ExecutionPolicy Bypass -File .\build_release.ps1 -SigningThumbprint $id
```
