use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use pbkdf2::pbkdf2_hmac;
use rand::RngCore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use std::fs;
use std::path::Path;

const PBKDF2_ITERS: u32 = 100_000;

#[derive(Debug, Serialize, Deserialize)]
pub struct EncryptedEnvelope {
    pub format: String,
    pub version: u32,
    pub kdf: String,
    pub iterations: u32,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AiProxyRequest {
    pub base_url: Option<String>,
    pub model: String,
    pub messages: Vec<Value>,
    pub anonymize: bool,
}

/// Encrypt any UTF-8 JSON backup using AES-256-GCM + PBKDF2-HMAC-SHA256.
pub fn encrypt_backup(plaintext_json: &str, passphrase: &str) -> Result<String, String> {
    if passphrase.chars().count() < 6 {
        return Err("加密口令至少需要 6 个字符".to_string());
    }
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce_bytes);

    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), &salt, PBKDF2_ITERS, &mut key);

    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext_json.as_bytes())
        .map_err(|_| "AES-GCM 加密失败".to_string())?;

    let env = EncryptedEnvelope {
        format: "LEGAL_WORKSPACE_ENC".to_string(),
        version: 1,
        kdf: "PBKDF2-HMAC-SHA256".to_string(),
        iterations: PBKDF2_ITERS,
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    };
    serde_json::to_string_pretty(&env).map_err(|e| e.to_string())
}

pub fn decrypt_backup(envelope_json: &str, passphrase: &str) -> Result<String, String> {
    let env: EncryptedEnvelope =
        serde_json::from_str(envelope_json).map_err(|_| "不是有效的 .lwenc 加密备份文件".to_string())?;
    let salt = B64.decode(&env.salt_b64).map_err(|_| "备份盐值损坏".to_string())?;
    let nonce_bytes = B64.decode(&env.nonce_b64).map_err(|_| "备份随机数损坏".to_string())?;
    let ciphertext = B64.decode(&env.ciphertext_b64).map_err(|_| "备份密文损坏".to_string())?;

    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), &salt, env.iterations.max(10_000), &mut key);

    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plain = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| "口令错误或备份文件已被篡改".to_string())?;
    String::from_utf8(plain).map_err(|_| "解密内容非合法 UTF-8".to_string())
}

/// Mandatory Rust-side PII anonymization before any prompt leaves the lawyer's PC.
pub fn anonymize_pii(text: &str) -> String {
    let id_re = Regex::new(r"\b[1-9]\d{5}(19|20)\d{2}(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])\d{3}[\dXx]\b").unwrap();
    let phone_re = Regex::new(r"\b1[3-9]\d{9}\b").unwrap();
    let bank_re = Regex::new(r"\b\d{16,19}\b").unwrap();
    let s1 = id_re.replace_all(text, "[已脱敏身份证号]");
    let s2 = phone_re.replace_all(&s1, "[已脱敏手机号]");
    bank_re.replace_all(&s2, "[已脱敏银行卡号]").into_owned()
}

pub fn save_backend_api_key(data_dir: &Path, api_key: &str, base_url: &str) -> Result<(), String> {
    let cfg_path = data_dir.join("ai_credentials.json");
    let body = json!({
        "apiKey": api_key.trim(),
        "baseUrl": if base_url.trim().is_empty() { "https://api.deepseek.com" } else { base_url.trim() }
    });
    fs::write(cfg_path, serde_json::to_string_pretty(&body).unwrap()).map_err(|e| e.to_string())
}

pub fn load_backend_api_config(data_dir: &Path) -> (String, String) {
    let cfg_path = data_dir.join("ai_credentials.json");
    if let Ok(raw) = fs::read_to_string(cfg_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let k = v.get("apiKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let b = v
                .get("baseUrl")
                .and_then(|x| x.as_str())
                .unwrap_or("https://api.deepseek.com")
                .to_string();
            return (k, b);
        }
    }
    (String::new(), "https://api.deepseek.com".to_string())
}

/// Rust-side DeepSeek AI proxy: API key never touches WebView/DOM; PII masking enforced on backend.
pub async fn call_deepseek_proxy(data_dir: &Path, req: AiProxyRequest) -> Result<Value, String> {
    let (api_key, saved_base) = load_backend_api_config(data_dir);
    if api_key.is_empty() {
        return Err("尚未在本地后端安全库中配置 DeepSeek API Key".to_string());
    }
    let base = req
        .base_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(saved_base);
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));

    let messages: Vec<Value> = req
        .messages
        .into_iter()
        .map(|mut m| {
            if req.anonymize {
                if let Some(c) = m.get("content").and_then(|x| x.as_str()) {
                    m["content"] = Value::String(anonymize_pii(c));
                }
            }
            m
        })
        .collect();

    let client = reqwest::Client::new();
    let resp = client
        .post(&url)
        .bearer_auth(&api_key)
        .json(&json!({
            "model": req.model,
            "messages": messages,
            "stream": false
        }))
        .send()
        .await
        .map_err(|e| format!("请求 DeepSeek 接口失败: {e}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(format!("DeepSeek 返回错误 ({code}): {txt}"));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| format!("解析 AI 响应失败: {e}"))
}
