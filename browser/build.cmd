@echo off
setlocal
cd /d "%~dp0"
if exist "..\..\..\work\cargo\bin\cargo.exe" (
 set "CARGO_HOME=%CD%\..\..\..\work\cargo"
 set "RUSTUP_HOME=%CD%\..\..\..\work\rustup"
 set "PATH=%CD%\..\..\..\work\cargo\bin;%PATH%"
)
cargo build --release --locked --target wasm32-unknown-unknown --target-dir target || exit /b 1
rustc --edition 2021 -O pack.rs -o target\pack.exe || exit /b 1
target\pack.exe "..\app" "..\Netflix" || exit /b 1
copy /Y "target\wasm32-unknown-unknown\release\kotobar_web.wasm" "..\Netflix\kotobar.wasm"
