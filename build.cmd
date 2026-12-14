@echo off
setlocal
cd /d "%~dp0"
if exist "..\..\work\cargo\bin\cargo.exe" (
  set "CARGO_HOME=%CD%\..\..\work\cargo"
  set "RUSTUP_HOME=%CD%\..\..\work\rustup"
  set "PATH=%CD%\..\..\work\cargo\bin;%PATH%"
)
cargo build --release --locked --target-dir target || exit /b 1
copy /Y "target\release\kiku.exe" "app\kiku.exe"

