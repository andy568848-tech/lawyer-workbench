mod db;
mod docx_export;
mod dossier;
mod security;

use db::{DbState, HealthReport};
use dossier::{CaseFilesResult, DossierFileInfo, DossierHit, IndexResult};
use security::AiProxyRequest;
use serde_json::{json, Value};
use std::fs;
use tauri::{Manager, State};

#[tauri::command]
fn db_load_state(db: State<'_, DbState>) -> Result<Value, String> {
    db.load_full_state()
}

#[tauri::command]
fn db_save_full_state(db: State<'_, DbState>, state: Value) -> Result<Value, String> {
    let rev = db.import_full_state(&state)?;
    Ok(json!({
        "ok": true,
        "revision": rev,
        "dataDir": db.data_dir.to_string_lossy()
    }))
}

#[tauri::command]
fn db_upsert_entity(
    db: State<'_, DbState>,
    entity_type: String,
    entity_id: String,
    payload: Value,
) -> Result<Value, String> {
    let rev = db.upsert_entity(&entity_type, &entity_id, &payload)?;
    Ok(json!({ "ok": true, "revision": rev }))
}

#[tauri::command]
fn db_delete_entity(
    db: State<'_, DbState>,
    entity_type: String,
    entity_id: String,
) -> Result<Value, String> {
    let rev = db.delete_entity(&entity_type, &entity_id)?;
    Ok(json!({ "ok": true, "revision": rev }))
}

#[tauri::command]
fn db_health_check(db: State<'_, DbState>) -> Result<HealthReport, String> {
    db.health_check()
}

#[tauri::command]
fn dossier_list_files(
    db: State<'_, DbState>,
    case_no: String,
    title: String,
) -> Result<CaseFilesResult, String> {
    dossier::list_case_files(&db, &case_no, &title)
}

#[tauri::command]
fn dossier_archive_file(
    db: State<'_, DbState>,
    case_no: String,
    title: String,
    subfolder: String,
    source_path: String,
) -> Result<DossierFileInfo, String> {
    dossier::archive_local_file(&db, &case_no, &title, &subfolder, &source_path)
}

#[tauri::command]
fn dossier_index_case(
    db: State<'_, DbState>,
    case_no: String,
    title: String,
) -> Result<IndexResult, String> {
    dossier::index_case_dossier(&db, &case_no, &title)
}

#[tauri::command]
fn dossier_search_fts(
    db: State<'_, DbState>,
    query: String,
    case_key: String,
) -> Result<Vec<DossierHit>, String> {
    dossier::search_dossier_fts(&db, &query, &case_key)
}

#[tauri::command]
fn export_formal_docx(
    save_path: String,
    title: String,
    content: String,
    header: String,
    table_headers: Option<Vec<String>>,
    table_rows: Option<Vec<Vec<String>>>,
) -> Result<Value, String> {
    let bytes = docx_export::build_formal_docx_bytes(
        &title,
        &content,
        &header,
        table_headers.as_deref(),
        table_rows.as_deref(),
    )?;
    fs::write(&save_path, bytes).map_err(|e| format!("写入 .docx 失败: {e}"))?;
    Ok(json!({ "ok": true, "savedPath": save_path }))
}

#[tauri::command]
fn export_encrypted_backup(
    db: State<'_, DbState>,
    save_path: String,
    passphrase: String,
) -> Result<Value, String> {
    let full = db.load_full_state()?;
    let plain = serde_json::to_string(&full).map_err(|e| e.to_string())?;
    let encrypted = security::encrypt_backup(&plain, &passphrase)?;
    fs::write(&save_path, encrypted).map_err(|e| format!("保存加密备份失败: {e}"))?;
    Ok(json!({ "ok": true, "savedPath": save_path }))
}

#[tauri::command]
fn import_encrypted_backup(
    db: State<'_, DbState>,
    file_path: String,
    passphrase: String,
) -> Result<Value, String> {
    let raw = fs::read_to_string(&file_path).map_err(|e| format!("读取备份失败: {e}"))?;
    let plain = security::decrypt_backup(&raw, &passphrase)?;
    let parsed: Value = serde_json::from_str(&plain).map_err(|e| e.to_string())?;
    let st = parsed.get("state").cloned().unwrap_or(parsed);
    let rev = db.import_full_state(&st)?;
    Ok(json!({ "ok": true, "revision": rev }))
}

#[tauri::command]
fn ai_save_credentials(
    db: State<'_, DbState>,
    api_key: String,
    base_url: String,
) -> Result<Value, String> {
    security::save_backend_api_key(&db.data_dir, &api_key, &base_url)?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
async fn ai_chat_proxy(
    db: State<'_, DbState>,
    req: AiProxyRequest,
) -> Result<Value, String> {
    security::call_deepseek_proxy(&db.data_dir, req).await
}

// ================= 本地界面热更新命令 =================

#[tauri::command]
fn ui_get_hot_update(db: State<'_, DbState>) -> Result<Option<String>, String> {
    let path = db.data_dir.join("hot_update.html");
    if !path.exists() {
        return Ok(None);
    }
    let html = fs::read_to_string(&path).map_err(|e| format!("读取热更新文件失败: {e}"))?;
    if html.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(html))
}

#[tauri::command]
fn ui_import_hot_update(db: State<'_, DbState>, source_path: String) -> Result<Value, String> {
    let content = fs::read_to_string(&source_path)
        .map_err(|e| format!("读取更新文件失败: {e}"))?;
    if !content.contains("<html") && !content.contains("<!DOCTYPE") && !content.contains("<body") {
        return Err("所选文件不是有效的 HTML 界面更新包".to_string());
    }
    let target = db.data_dir.join("hot_update.html");
    let backup = db.data_dir.join("hot_update.bak.html");
    if target.exists() {
        let _ = fs::copy(&target, &backup);
    }
    fs::write(&target, content).map_err(|e| format!("保存热更新文件失败: {e}"))?;
    Ok(json!({
        "ok": true,
        "savedPath": target.to_string_lossy()
    }))
}

#[tauri::command]
fn ui_reset_hot_update(db: State<'_, DbState>) -> Result<Value, String> {
    let target = db.data_dir.join("hot_update.html");
    if target.exists() {
        fs::remove_file(&target).map_err(|e| format!("移除热更新文件失败: {e}"))?;
    }
    Ok(json!({ "ok": true }))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Focus existing window instead of crashing or opening duplicate instances!
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let fallback = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir());
            let db_state = DbState::open(&fallback).expect("Failed to initialize SQLite WAL database");
            app.manage(db_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            db_load_state,
            db_save_full_state,
            db_upsert_entity,
            db_delete_entity,
            db_health_check,
            dossier_list_files,
            dossier_archive_file,
            dossier_index_case,
            dossier_search_fts,
            export_formal_docx,
            export_encrypted_backup,
            import_encrypted_backup,
            ai_save_credentials,
            ai_chat_proxy,
            ui_get_hot_update,
            ui_import_hot_update,
            ui_reset_hot_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Legal Workspace Pro");
}