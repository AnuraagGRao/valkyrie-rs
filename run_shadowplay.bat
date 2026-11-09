@echo off
title VALKYRIE ZERO-OBS // AUTONOMOUS SHADOWPLAY ENGINE (KEI OS)
cd /d "%~dp0"

echo ===================================================================
echo [VALKYRIE] Launching Zero-OBS Standalone ShadowPlay Engine...
echo [VALKYRIE] Native Direct3D/GDI Display Capture + Hardware NVENC
echo ===================================================================

if exist "target\release\valkyrie-rs.exe" (
    "target\release\valkyrie-rs.exe" --standalone %*
) else if exist "target\x86_64-pc-windows-gnu\release\valkyrie-rs.exe" (
    "target\x86_64-pc-windows-gnu\release\valkyrie-rs.exe" --standalone %*
) else (
    cargo run --release -- --standalone %*
)
pause

