use crate::db::DbState;
use chrono::{DateTime, Local};
use encoding_rs::GB18030;
use quick_xml::events::Event;
use quick_xml::Reader;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub const CASE_SUBFOLDERS: &[&str] = &[
    "01_委托手续",
    "02_起诉与答辩",
    "03_证据材料",
    "04_庭审笔录",
    "05_结案归档",
];

#[derive(Debug, Serialize, Deserialize)]
pub struct DossierFileInfo {
    pub name: String,
    pub ext: String,
    pub subfolder: String,
    #[serde(rename = "relPath")]
    pub rel_path: String,
    #[serde(rename = "absPath")]
    pub abs_path: String,
    pub size: u64,
    pub mtime: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CaseFilesResult {
    pub ok: bool,
    #[serde(rename = "caseDir")]
    pub case_dir: String,
    #[serde(rename = "caseKey")]
    pub case_key: String,
    pub files: Vec<DossierFileInfo>,
    #[serde(rename = "indexedPages")]
    pub indexed_pages: i64,
    #[serde(rename = "pdfEngine")]
    pub pdf_engine: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DossierHit {
    #[serde(rename = "caseKey")]
    pub case_key: String,
    #[serde(rename = "relPath")]
    pub rel_path: String,
    #[serde(rename = "absPath")]
    pub abs_path: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    pub subfolder: String,
    #[serde(rename = "pageNum")]
    pub page_num: i64,
    pub snippet: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct IndexResult {
    pub ok: bool,
    #[serde(rename = "filesIndexed")]
    pub files_indexed: usize,
    #[serde(rename = "pagesIndexed")]
    pub pages_indexed: usize,
    #[serde(rename = "pdfEngine")]
    pub pdf_engine: String,
}

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "未命名".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub fn ensure_case_dir(db: &DbState, case_no: &str, title: &str) -> Result<PathBuf, String> {
    let folder = sanitize(&format!("{case_no}_{title}"));
    let c_dir = db.cases_dir.join(folder);
    for sub in CASE_SUBFOLDERS {
        fs::create_dir_all(c_dir.join(sub)).map_err(|e| format!("创建案件目录失败: {e}"))?;
    }
    Ok(c_dir)
}

/// Native OS streaming file copy (zero Base64 memory overhead — safely handles 200MB+ scans).
pub fn archive_local_file(
    db: &DbState,
    case_no: &str,
    title: &str,
    subfolder: &str,
    source_path: &str,
) -> Result<DossierFileInfo, String> {
    let src = Path::new(source_path);
    if !src.is_file() {
        return Err("源文件不存在或不可读".to_string());
    }
    let sub = if CASE_SUBFOLDERS.contains(&subfolder) {
        subfolder
    } else {
        "03_证据材料"
    };
    let c_dir = ensure_case_dir(db, case_no, title)?;
    let orig_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("未命名文件");
    let dst = c_dir.join(sub).join(sanitize(orig_name));
    fs::copy(src, &dst).map_err(|e| format!("归档文件失败: {e}"))?;

    let _ = index_case_dossier(db, case_no, title);

    let meta = fs::metadata(&dst).map_err(|e| e.to_string())?;
    let rel = dst
        .strip_prefix(&db.data_dir)
        .unwrap_or(&dst)
        .to_string_lossy()
        .replace('\\', "/");
    let ext = dst
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();
    let mtime = meta
        .modified()
        .ok()
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default();

    Ok(DossierFileInfo {
        name: dst
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(orig_name)
            .to_string(),
        ext,
        subfolder: sub.to_string(),
        rel_path: rel,
        abs_path: dst.to_string_lossy().to_string(),
        size: meta.len(),
        mtime,
    })
}

pub fn list_case_files(db: &DbState, case_no: &str, title: &str) -> Result<CaseFilesResult, String> {
    let c_dir = ensure_case_dir(db, case_no, title)?;
    let case_key = c_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    let mut files = Vec::new();
    for sub in CASE_SUBFOLDERS {
        let sub_dir = c_dir.join(sub);
        if let Ok(entries) = fs::read_dir(&sub_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| format!(".{}", s.to_lowercase()))
                    .unwrap_or_default();
                let rel = p
                    .strip_prefix(&db.data_dir)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mtime = meta
                    .modified()
                    .ok()
                    .map(|t| {
                        let dt: DateTime<Local> = t.into();
                        dt.format("%Y-%m-%d %H:%M").to_string()
                    })
                    .unwrap_or_default();

                files.push(DossierFileInfo {
                    name,
                    ext,
                    subfolder: (*sub).to_string(),
                    rel_path: rel,
                    abs_path: p.to_string_lossy().to_string(),
                    size: meta.len(),
                    mtime,
                });
            }
        }
    }

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let indexed_pages: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dossier_pages WHERE case_key = ?1",
            params![&case_key],
            |r| r.get(0),
        )
        .unwrap_or(0);

    Ok(CaseFilesResult {
        ok: true,
        case_dir: c_dir.to_string_lossy().to_string(),
        case_key,
        files,
        indexed_pages,
        pdf_engine: "rust-pdf-extract + FTS5".to_string(),
    })
}

fn decode_text_auto(bytes: &[u8]) -> String {
    let slice = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    };
    if let Ok(s) = std::str::from_utf8(slice) {
        return s.to_string();
    }
    let (cow, _, _) = GB18030.decode(slice);
    cow.into_owned()
}

fn extract_docx_text(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut doc_xml = archive.by_name("word/document.xml").ok()?;
    let mut xml = String::new();
    doc_xml.read_to_string(&mut xml).ok()?;

    let mut reader = Reader::from_str(&xml);
    let mut out = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    out.push_str(&t);
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"w:p" => {
                out.push('\n');
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    Some(out)
}

fn chunk_pages(text: &str, chunk_chars: usize) -> Vec<(i64, String)> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let mut pages = Vec::new();
    let mut idx = 0;
    let mut page_num = 1;
    while idx < chars.len() {
        let end = (idx + chunk_chars).min(chars.len());
        let s: String = chars[idx..end].iter().collect();
        if !s.trim().is_empty() {
            pages.push((page_num, s));
            page_num += 1;
        }
        idx = end;
    }
    pages
}

fn extract_file_pages(path: &Path) -> Vec<(i64, String)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "txt" | "md" | "csv" | "json" | "log" => {
            if let Ok(bytes) = fs::read(path) {
                let text = decode_text_auto(&bytes);
                return chunk_pages(&text, 1800);
            }
        }
        "docx" => {
            if let Some(text) = extract_docx_text(path) {
                return chunk_pages(&text, 1800);
            }
        }
        "pdf" => {
            if let Ok(text) = pdf_extract::extract_text(path) {
                if text.contains('\x0c') {
                    return text
                        .split('\x0c')
                        .enumerate()
                        .filter_map(|(i, p)| {
                            let t = p.trim();
                            if t.is_empty() {
                                None
                            } else {
                                Some(((i + 1) as i64, t.to_string()))
                            }
                        })
                        .collect();
                }
                return chunk_pages(&text, 1800);
            }
        }
        _ => {}
    }
    Vec::new()
}

pub fn index_case_dossier(db: &DbState, case_no: &str, title: &str) -> Result<IndexResult, String> {
    let c_dir = ensure_case_dir(db, case_no, title)?;
    let case_key = c_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

    let mut extracted = Vec::new();
    let mut files_indexed = 0usize;

    for sub in CASE_SUBFOLDERS {
        let sub_dir = c_dir.join(sub);
        if let Ok(entries) = fs::read_dir(&sub_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let pages = extract_file_pages(&p);
                if pages.is_empty() {
                    continue;
                }
                files_indexed += 1;
                let fname = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let rel = p
                    .strip_prefix(&db.data_dir)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                for (pg, content) in pages {
                    extracted.push((rel.clone(), fname.clone(), (*sub).to_string(), pg, content));
                }
            }
        }
    }

    let pages_indexed = extracted.len();
    let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM dossier_pages WHERE case_key = ?1", params![&case_key])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM dossier_fts WHERE case_key = ?1", params![&case_key])
        .map_err(|e| e.to_string())?;

    for (rel, fname, sub, pg, content) in extracted {
        tx.execute(
            "INSERT INTO dossier_pages(case_key, rel_path, file_name, subfolder, page_num, content, indexed_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![&case_key, &rel, &fname, &sub, pg, &content, &now],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO dossier_fts(case_key, rel_path, file_name, subfolder, page_num, content)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![&case_key, &rel, &fname, &sub, pg, &content],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;

    Ok(IndexResult {
        ok: true,
        files_indexed,
        pages_indexed,
        pdf_engine: "rust-pdf-extract + FTS5".to_string(),
    })
}

/// FTS5 inverted search with multi-keyword support; automatically falls back to LIKE for <3-char queries.
pub fn search_dossier_fts(
    db: &DbState,
    query: &str,
    case_key: &str,
) -> Result<Vec<DossierHit>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut hits = Vec::new();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let use_fts = terms.iter().all(|t| t.chars().count() >= 3);

    if use_fts {
        let fts_query = terms
            .iter()
            .map(|t| format!("\"{}\"", t.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = if case_key.is_empty() {
            "SELECT case_key, rel_path, file_name, subfolder, page_num,
                    snippet(dossier_fts, 5, '【', '】', '...', 24)
             FROM dossier_fts WHERE dossier_fts MATCH ?1 LIMIT 60"
        } else {
            "SELECT case_key, rel_path, file_name, subfolder, page_num,
                    snippet(dossier_fts, 5, '【', '】', '...', 24)
             FROM dossier_fts WHERE dossier_fts MATCH ?1 AND case_key = ?2 LIMIT 60"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<DossierHit> {
            let rel: String = r.get(1)?;
            let abs = db.data_dir.join(&rel).to_string_lossy().to_string();
            Ok(DossierHit {
                case_key: r.get(0)?,
                rel_path: rel,
                abs_path: abs,
                file_name: r.get(2)?,
                subfolder: r.get(3)?,
                page_num: r.get(4)?,
                snippet: r.get(5)?,
            })
        };
        if case_key.is_empty() {
            for row in stmt.query_map(params![&fts_query], map_row).map_err(|e| e.to_string())?.flatten() {
                hits.push(row);
            }
        } else {
            for row in stmt.query_map(params![&fts_query, case_key], map_row).map_err(|e| e.to_string())?.flatten() {
                hits.push(row);
            }
        }
        return Ok(hits);
    }

    // Short-term (<3 chars, e.g. 2-char Chinese words like "违约") exact LIKE fallback
    let like = format!("%{q}%");
    let sql = if case_key.is_empty() {
        "SELECT case_key, rel_path, file_name, subfolder, page_num, content
         FROM dossier_pages WHERE content LIKE ?1 ORDER BY file_name, page_num LIMIT 60"
    } else {
        "SELECT case_key, rel_path, file_name, subfolder, page_num, content
         FROM dossier_pages WHERE content LIKE ?1 AND case_key = ?2 ORDER BY file_name, page_num LIMIT 60"
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let build_snip = |content: String| -> String {
        if let Some(pos) = content.find(q) {
            let start = content[..pos]
                .char_indices()
                .rev()
                .nth(45)
                .map(|(i, _)| i)
                .unwrap_or(0);
            let end = content[pos..]
                .char_indices()
                .nth(100)
                .map(|(i, _)| pos + i)
                .unwrap_or(content.len());
            format!(
                "{}{}{}",
                if start > 0 { "..." } else { "" },
                content[start..end].replace('\n', " "),
                if end < content.len() { "..." } else { "" }
            )
        } else {
            content.chars().take(120).collect::<String>().replace('\n', " ")
        }
    };
    let map_row = |r: &rusqlite::Row| -> rusqlite::Result<DossierHit> {
        let rel: String = r.get(1)?;
        let abs = db.data_dir.join(&rel).to_string_lossy().to_string();
        let content: String = r.get(5)?;
        Ok(DossierHit {
            case_key: r.get(0)?,
            rel_path: rel,
            abs_path: abs,
            file_name: r.get(2)?,
            subfolder: r.get(3)?,
            page_num: r.get(4)?,
            snippet: build_snip(content),
        })
    };
    if case_key.is_empty() {
        for row in stmt.query_map(params![&like], map_row).map_err(|e| e.to_string())?.flatten() {
            hits.push(row);
        }
    } else {
        for row in stmt.query_map(params![&like, case_key], map_row).map_err(|e| e.to_string())?.flatten() {
            hits.push(row);
        }
    }
    Ok(hits)
}
