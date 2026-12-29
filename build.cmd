@echo off
setlocal
set "BUILD_APP=1"
set "BUILD_TRANSLATOR=1"

if "%~1"=="" goto :args_done
if /I "%~1"=="--app-only" (
  set "BUILD_TRANSLATOR=0"
  goto :check_extra_args
)
if /I "%~1"=="--translator-only" (
  set "BUILD_APP=0"
  goto :check_extra_args
)
if /I "%~1"=="--help" goto :usage
if /I "%~1"=="-h" goto :usage
if "%~1"=="/?" goto :usage

echo Unknown option: %~1
echo Run "build.cmd --help" for usage.
exit /b 1

:check_extra_args
if not "%~2"=="" (
  echo Unexpected extra argument: %~2
  echo Run "build.cmd --help" for usage.
  exit /b 1
)

:args_done
pushd "%~dp0" >nul 2>&1
if errorlevel 1 goto :pushd_failed

if exist "..\..\work\cargo\bin\cargo.exe" call :use_local_cargo

where cargo >nul 2>&1
if errorlevel 1 (
  echo Rust Cargo was not found in PATH.
  echo Install the Windows x64 MSVC Rust toolchain, or ensure ..\..\work\cargo\bin\cargo.exe is present.
  popd >nul 2>&1
  exit /b 1
)

if "%BUILD_APP%"=="1" (
  echo Building KotoBar Windows app ^(release^)...
  cargo build --release --locked --target-dir target
  if errorlevel 1 goto :build_failed
  if not exist "app" mkdir "app"
  copy /Y "target\release\kotobar.exe" "app\kotobar.exe" >nul
  if errorlevel 1 (
    echo Failed to copy target\release\kotobar.exe to app\kotobar.exe. Close KotoBar if it is running and retry.
    goto :build_failed
  )
  echo Staged app\kotobar.exe
)

if "%BUILD_TRANSLATOR%"=="1" (
  echo Building KotoBar offline translator ^(release^)...
  cargo build --manifest-path "translator\Cargo.toml" --release --locked --target-dir "translator\target"
  if errorlevel 1 goto :build_failed
  copy /Y "translator\target\release\kotobar_translate.exe" "translator\kotobar_pool.exe" >nul
  if errorlevel 1 (
    echo Failed to copy translator\target\release\kotobar_translate.exe to translator\kotobar_pool.exe. Close KotoBar if it is running and retry.
    goto :build_failed
  )
  echo Staged translator\kotobar_pool.exe
)

popd >nul 2>&1
exit /b 0

:use_local_cargo
set "CARGO_HOME=%CD%\..\..\work\cargo"
set "RUSTUP_HOME=%CD%\..\..\work\rustup"
set "PATH=%CD%\..\..\work\cargo\bin;%PATH%"
exit /b 0

:pushd_failed
echo Could not open repository directory: "%~dp0"
exit /b 1

:build_failed
popd >nul 2>&1
exit /b 1

:usage
echo Usage: build.cmd [--app-only ^| --translator-only ^| --help]
echo.
echo   ^(no arguments^)    Build and stage both app\kotobar.exe and translator\kotobar_pool.exe.
echo   --app-only        Build and stage only app\kotobar.exe.
echo   --translator-only Build and stage only translator\kotobar_pool.exe.
echo.
echo Next step for a portable Windows x64 bundle:
echo   powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1 -PreparedApp ^<bundle-dir^> -UseLocalBuild -Destination ^<output-dir^>
exit /b 0
