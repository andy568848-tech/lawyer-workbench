@echo off
cd /d "%~dp0"
title Generate Tauri Auto-Updater Signing Keys
echo Generating Ed25519 signing keypair for in-app auto-updates...
npx @tauri-apps/cli signer generate -w "%~dp0updater_private.key"
echo.
echo [DONE] Copy updater_private.key content into GitHub Secret: TAURI_SIGNING_PRIVATE_KEY
echo [DONE] Copy updater_private.key.pub content into GitHub Secret: TAURI_UPDATER_PUBKEY
echo [IMPORTANT] NEVER commit updater_private.key to Git!
pause
