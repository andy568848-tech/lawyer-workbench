@echo off
setlocal
cd /d "%~dp0"
title Build Legal Workspace Pro (Tauri Windows Installer)
echo ============================================================
echo  Legal Workspace V6.0 Pro - Windows Installer Builder
echo ============================================================
where node >nul 2>nul || (echo [ERROR] Node.js 18+ required: https://nodejs.org/ & pause & exit /b 1)
where cargo >nul 2>nul || (echo [ERROR] Rust toolchain required: https://rustup.rs/ & pause & exit /b 1)
echo [1/3] Installing npm dependencies...
call npm install || (echo [ERROR] npm install failed & pause & exit /b 1)
echo [2/3] TypeScript type-check...
call npx tsc --noEmit || (echo [ERROR] TypeScript check failed & pause & exit /b 1)
echo [3/3] Building Tauri Windows NSIS installer (.exe)...
call npm run tauri build || (echo [ERROR] Tauri build failed & pause & exit /b 1)
echo.
echo [SUCCESS] Installer generated under: src-tauri\target\release\bundle\nsis\
pause
