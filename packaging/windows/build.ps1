# Builds a portable ZIP in target\dist (run on Windows with the Rust toolchain).
# For an .msi, use cargo-wix with packaging\windows\main.wxs (to be added).
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$version = (Select-String -Path app\Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
cargo build --release -p lucida
$dist = "target\dist\Lucida"
Remove-Item -Recurse -Force $dist -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item target\release\lucida.exe $dist\Lucida.exe
Copy-Item assets\icon-256.png $dist\
# An empty lucida-portable.toml makes this copy keep its settings next to the executable.
New-Item -ItemType File -Force "$dist\lucida-portable.toml" | Out-Null
Compress-Archive -Force -Path $dist -DestinationPath "target\dist\Lucida-$version-windows-x64.zip"
