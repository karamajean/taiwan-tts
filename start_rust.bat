@echo off
rem Start TaiwanTTS.exe. Build it first if dist\TaiwanTTS.exe does not exist.
setlocal
cd /d "%~dp0"
set "EXE=dist\TaiwanTTS.exe"
if exist "%EXE%" goto run

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] %EXE% not found, and Rust ^(cargo^) is not installed.
    echo Install Rust from https://rustup.rs and run this file again.
    pause
    exit /b 1
)

echo Building TaiwanTTS.exe, the first build takes about 1-2 minutes...
pushd rust
cargo build --release
if errorlevel 1 goto failed
popd
if not exist dist mkdir dist
copy /y "rust\target\release\TaiwanTTS.exe" "%EXE%" >nul
if errorlevel 1 goto failed

:run
start "" "%EXE%"
exit /b 0

:failed
echo [ERROR] Build failed. See the messages above.
pause
exit /b 1
