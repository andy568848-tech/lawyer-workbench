use chrono::Local;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const ALLOWED_TABLES: &[&str] = &[
    "cases",
    "clients",
    "consultations",
    "events",
    "tasks",
    "evidences",
    "finance",
    "documents",
    "notes",
    "logs",
    "risks",
    "laws",
    "precedents",
    "timelines",
    "claims",
    "redlines",
];

pub struct DbState {
    pub data_dir: PathBuf,
    pub cases_dir: PathBuf,
    pub snap_dir: PathBuf,
    pub db_path: PathBuf,
    pub conn: Mutex<Connection>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HealthReport {
    pub ok: bool,
    pub integrity: String,
    pub data_dir: String,
    pub db_path: String,
    pub entity_counts: Value,
    pub revision: i64,
}

/// Resolve writable D:\LawyerWorkbenchData on Windows; safely fallback to local AppData if D:\ is read-only/absent.
pub fn resolve_data_dir(fallback_root: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    let candidates = vec![
        PathBuf::from(r"D:\LawyerWorkbenchData"),
        fallback_root.join("LawyerWorkbenchData"),
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates = vec![fallback_root.join("LawyerWorkbenchData")];

    for cand in candidates {
        if fs::create_dir_all(cand.join("案件卷宗")).is_ok()
            && fs::create_dir_all(cand.join("snapshots")).is_ok()
        {
            let probe = cand.join(".write_probe");
            if fs::write(&probe, b"ok").is_ok() {
                let _ = fs::remove_file(&probe);
                return cand;
            }
        }
    }
    let fb = fallback_root.join("LawyerWorkbenchData");
    let _ = fs::create_dir_all(fb.join("案件卷宗"));
    let _ = fs::create_dir_all(fb.join("snapshots"));
    fb
}

impl DbState {
    pub fn open(fallback_root: &Path) -> Result<Self, String> {
        let data_dir = resolve_data_dir(fallback_root);
        let cases_dir = data_dir.join("案件卷宗");
        let snap_dir = data_dir.join("snapshots");
        let db_path = data_dir.join("workspace_pro.db");

        let conn = Connection::open(&db_path).map_err(|e| format!("打开数据库失败: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA foreign_keys = ON;",
        )
        .map_err(|e| format!("初始化 PRAGMA 失败: {e}"))?;

        // Startup integrity self-check
        let check: String = conn
            .query_row("PRAGMA quick_check;", [], |r| r.get(0))
            .unwrap_or_else(|_| "error".to_string());
        if check.to_lowercase() != "ok" {
            // Preserve corrupted file & open clean DB so the app never crashes on startup
            drop(conn);
            let backup = data_dir.join(format!(
                "workspace_pro_corrupt_{}.db",
                Local::now().format("%Y%m%d_%H%M%S")
            ));
            let _ = fs::rename(&db_path, &backup);
            let fresh = Connection::open(&db_path).map_err(|e| format!("重建数据库失败: {e}"))?;
            Self::init_schema(&fresh)?;
            return Ok(Self {
                data_dir,
                cases_dir,
                snap_dir,
                db_path,
                conn: Mutex::new(fresh),
            });
        }

        Self::init_schema(&conn)?;
        let state = Self {
            data_dir,
            cases_dir,
            snap_dir,
            db_path,
            conn: Mutex::new(conn),
        };
        // Auto-migrate legacy Python workspace.db if workspace_pro.db is empty
        let _ = state.migrate_legacy_db_if_needed();
        Ok(state)
    }

    fn init_schema(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (
                k TEXT PRIMARY KEY,
                v TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS entities (
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                payload TEXT NOT NULL,
                version INTEGER NOT NULL DEFAULT 1,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (entity_type, entity_id)
            );
            CREATE INDEX IF NOT EXISTS idx_entities_type ON entities(entity_type);

            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                case_count INTEGER NOT NULL DEFAULT 0,
                payload TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS dossier_pages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                case_key TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                file_name TEXT NOT NULL,
                subfolder TEXT NOT NULL,
                page_num INTEGER NOT NULL,
                content TEXT NOT NULL,
                indexed_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_dossier_case ON dossier_pages(case_key);
            CREATE INDEX IF NOT EXISTS idx_dossier_path ON dossier_pages(rel_path);

            -- FTS5 inverted index (trigram tokenizer supports Chinese substring & multi-term queries)
            CREATE VIRTUAL TABLE IF NOT EXISTS dossier_fts USING fts5(
                case_key UNINDEXED,
                rel_path UNINDEXED,
                file_name,
                subfolder UNINDEXED,
                page_num UNINDEXED,
                content,
                tokenize='trigram'
            );",
        )
        .map_err(|e| format!("建表失败: {e}"))?;
        Ok(())
    }

    /// Migrate legacy D:\LawyerWorkbenchData\workspace.db (kv_store.full_state) into normalized entities table.
    fn migrate_legacy_db_if_needed(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM entities", [], |r| r.get(0))
            .unwrap_or(0);
        if count > 0 {
            return Ok(());
        }
        let legacy_path = self.data_dir.join("workspace.db");
        if !legacy_path.is_file() {
            return Ok(());
        }
        let legacy = match Connection::open(&legacy_path) {
            Ok(c) => c,
            Err(_) => return Ok(()),
        };
        let raw: Result<String, _> =
            legacy.query_row("SELECT v FROM kv_store WHERE k = 'full_state'", [], |r| {
                r.get(0)
            });
        if let Ok(json_str) = raw {
            if let Ok(val) = serde_json::from_str::<Value>(&json_str) {
                drop(conn);
                let _ = self.import_full_state(&val);
            }
        }
        Ok(())
    }

    pub fn load_full_state(&self) -> Result<Value, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut map = serde_json::Map::new();

        // Load settings from meta
        if let Ok(s_raw) = conn.query_row::<String, _, _>(
            "SELECT v FROM meta WHERE k = 'settings'",
            [],
            |r| r.get(0),
        ) {
            if let Ok(s_val) = serde_json::from_str::<Value>(&s_raw) {
                map.insert("settings".to_string(), s_val);
            }
        }

        for tbl in ALLOWED_TABLES {
            let mut stmt = conn
                .prepare("SELECT payload FROM entities WHERE entity_type = ?1 ORDER BY updated_at DESC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![tbl], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut arr = Vec::new();
            for row in rows.flatten() {
                if let Ok(v) = serde_json::from_str::<Value>(&row) {
                    arr.push(v);
                }
            }
            map.insert((*tbl).to_string(), Value::Array(arr));
        }

        let rev: i64 = conn
            .query_row::<String, _, _>("SELECT v FROM meta WHERE k = 'revision'", [], |r| r.get(0))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);

        let has_data = map
            .get("cases")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false)
            || map.contains_key("settings");

        Ok(json!({
            "ok": true,
            "revision": rev,
            "dataDir": self.data_dir.to_string_lossy(),
            "state": if has_data { Value::Object(map) } else { Value::Null }
        }))
    }

    /// Incremental single-entity upsert (millisecond write, zero full-JSON bloat).
    pub fn upsert_entity(&self, entity_type: &str, entity_id: &str, payload: &Value) -> Result<i64, String> {
        if !ALLOWED_TABLES.contains(&entity_type) {
            return Err(format!("不支持的实体类型: {entity_type}"));
        }
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let body = serde_json::to_string(payload).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO entities(entity_type, entity_id, payload, version, updated_at)
             VALUES(?1, ?2, ?3, 1, ?4)
             ON CONFLICT(entity_type, entity_id) DO UPDATE SET
               payload = excluded.payload,
               version = entities.version + 1,
               updated_at = excluded.updated_at",
            params![entity_type, entity_id, body, now],
        )
        .map_err(|e| e.to_string())?;
        let new_rev = Self::bump_revision(&conn, &now)?;
        Ok(new_rev)
    }

    pub fn delete_entity(&self, entity_type: &str, entity_id: &str) -> Result<i64, String> {
        if !ALLOWED_TABLES.contains(&entity_type) {
            return Err(format!("不支持的实体类型: {entity_type}"));
        }
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM entities WHERE entity_type = ?1 AND entity_id = ?2",
            params![entity_type, entity_id],
        )
        .map_err(|e| e.to_string())?;
        Self::bump_revision(&conn, &now)
    }

    /// Atomic full-state sync (used on initial import, snapshot restore, or bulk state update).
    pub fn import_full_state(&self, state_val: &Value) -> Result<i64, String> {
        let obj = state_val
            .as_object()
            .ok_or_else(|| "无效的状态对象".to_string())?;
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        if let Some(settings) = obj.get("settings") {
            let s_str = serde_json::to_string(settings).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO meta(k, v, updated_at) VALUES('settings', ?1, ?2)
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v, updated_at = excluded.updated_at",
                params![s_str, now],
            )
            .map_err(|e| e.to_string())?;
        }

        for tbl in ALLOWED_TABLES {
            if let Some(arr) = obj.get(*tbl).and_then(|v| v.as_array()) {
                tx.execute("DELETE FROM entities WHERE entity_type = ?1", params![tbl])
                    .map_err(|e| e.to_string())?;
                for (idx, item) in arr.iter().enumerate() {
                    let eid = item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("{tbl}_{idx}"));
                    let body = serde_json::to_string(item).map_err(|e| e.to_string())?;
                    tx.execute(
                        "INSERT INTO entities(entity_type, entity_id, payload, version, updated_at)
                         VALUES(?1, ?2, ?3, 1, ?4)",
                        params![tbl, eid, body, now],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }

        let rev = Self::bump_revision(&tx, &now)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(rev)
    }

    pub fn health_check(&self) -> Result<HealthReport, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let integrity: String = conn
            .query_row("PRAGMA quick_check;", [], |r| r.get(0))
            .unwrap_or_else(|_| "error".to_string());
        let rev: i64 = conn
            .query_row::<String, _, _>("SELECT v FROM meta WHERE k = 'revision'", [], |r| r.get(0))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut counts = serde_json::Map::new();
        for tbl in &["cases", "clients", "evidences", "documents", "events", "tasks", "finance"] {
            let c: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM entities WHERE entity_type = ?1",
                    params![tbl],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            counts.insert((*tbl).to_string(), json!(c));
        }
        Ok(HealthReport {
            ok: integrity.to_lowercase() == "ok",
            integrity,
            data_dir: self.data_dir.to_string_lossy().to_string(),
            db_path: self.db_path.to_string_lossy().to_string(),
            entity_counts: Value::Object(counts),
            revision: rev,
        })
    }

    fn bump_revision(conn: &Connection, now: &str) -> Result<i64, String> {
        let cur: i64 = conn
            .query_row::<String, _, _>("SELECT v FROM meta WHERE k = 'revision'", [], |r| r.get(0))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let next = cur + 1;
        conn.execute(
            "INSERT INTO meta(k, v, updated_at) VALUES('revision', ?1, ?2)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v, updated_at = excluded.updated_at",
            params![next.to_string(), now],
        )
        .map_err(|e| e.to_string())?;
        Ok(next)
    }
}
