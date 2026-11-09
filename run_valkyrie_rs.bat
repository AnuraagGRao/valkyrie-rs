@echo off
title VALKYRIE-RS // NATIVE REPLAY ENGINE (KEI OS)
cd /d "%~dp0"

echo [VALKYRIE-RS] Launching native Rust replay engine...
if exist "target\release\valkyrie-rs.exe" (
    "target\release\valkyrie-rs.exe" %*
) else if exist "target\x86_64-pc-windows-gnu\release\valkyrie-rs.exe" (
    "target\x86_64-pc-windows-gnu\release\valkyrie-rs.exe" %*
) else (
    cargo run --release -- %*
)
pause
