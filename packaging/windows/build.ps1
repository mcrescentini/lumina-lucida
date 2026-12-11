# Builds Lucida for Windows (run on Windows with the Rust toolchain) into target\dist:
#   - a portable ZIP (settings kept next to the executable)
#   - an MSI installer when WiX v5 is installed (see lucida.wxs)
# Signing: set WINDOWS_SIGN_CERT (path to .pfx) and WINDOWS_SIGN_PASSWORD to sign with signtool.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$version = (Select-String -Path app\Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
cargo build --release -p lucida
$bin = "target\release"
Copy-Item THIRD-PARTY-NOTICES.md $bin\ -Force

if ($env:WINDOWS_SIGN_CERT) {
    signtool sign /f $env:WINDOWS_SIGN_CERT /p $env:WINDOWS_SIGN_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "$bin\lucida.exe"
}

$dist = "target\dist"
New-Item -ItemType Directory -Force $dist | Out-Null
$portable = "$dist\Lucida"
Remove-Item -Recurse -Force $portable -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item "$bin\lucida.exe" "$portable\Lucida.exe"
Copy-Item THIRD-PARTY-NOTICES.md, README.md $portable\
New-Item -ItemType File -Force "$portable\lucida-portable.toml" | Out-Null
Compress-Archive -Force -Path $portable -DestinationPath "$dist\Lucida-$version-windows-x64.zip"

if (Get-Command wix -ErrorAction SilentlyContinue) {
    # Plain-text licence for the wizard page.
    $rtf = "$env:TEMP\lucida-license.rtf"
    "{\rtf1\ansi Lucida is free software licensed under the GNU General Public License, version 3 or later (see LICENSE); it comes with no warranty. See THIRD-PARTY-NOTICES.md for the libraries it contains.}" | Set-Content $rtf
    wix build packaging\windows\lucida.wxs -arch x64 -ext WixToolset.UI.wixext `
        -d Version=$version -d BinDir=$bin -d IconPath=assets\lucida.ico -d LicenseRtf=$rtf `
        -o "$dist\Lucida-$version-windows-x64.msi"
    if ($env:WINDOWS_SIGN_CERT) {
        signtool sign /f $env:WINDOWS_SIGN_CERT /p $env:WINDOWS_SIGN_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "$dist\Lucida-$version-windows-x64.msi"
    }
} else {
    Write-Warning "WiX not found: only the portable ZIP was built (dotnet tool install -g wix)"
}
