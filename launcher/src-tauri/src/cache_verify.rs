use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use tauri::command;

#[derive(Debug, Serialize)]
pub struct CacheCheck {
    pub ok: bool,
    pub issues: Vec<String>,
}

fn cache_root(config: &crate::config::Config) -> Option<PathBuf> {
    if config.paths.cache_dir.as_os_str().is_empty() {
        None
    } else {
        Some(config.paths.cache_dir.clone())
    }
}

#[command]
pub fn verify_cache(config: crate::config::Config) -> CacheCheck {
    let mut issues = Vec::new();
    let Some(root) = cache_root(&config) else {
        return CacheCheck { ok: false, issues: vec!["Cache folder is not set.".into()] };
    };
    if !root.exists() {
        issues.push("Cache folder does not exist.".into());
        return CacheCheck { ok: false, issues };
    }
    // Check created-pipelines.bin header.
    let pipelines = root.join("created-pipelines.bin");
    if pipelines.exists() {
        match fs::read(&pipelines) {
            Ok(bytes) => {
                if bytes.len() < 8 || &bytes[..8] != b"VICPSOS1" {
                    issues.push("created-pipelines.bin has a bad header.".into());
                }
            }
            Err(e) => issues.push(format!("Cannot read created-pipelines.bin: {e}")),
        }
    }
    // Check created-shaders.bin header.
    let shaders = root.join("created-shaders.bin");
    if shaders.exists() {
        match fs::read(&shaders) {
            Ok(bytes) => {
                if bytes.len() < 8 || &bytes[..8] != b"VICPSHD1" {
                    issues.push("created-shaders.bin has a bad header.".into());
                }
            }
            Err(e) => issues.push(format!("Cannot read created-shaders.bin: {e}")),
        }
    }
    // Check blobs directory.
    let blobs = root.join("blobs");
    if !blobs.exists() {
        issues.push("Blobs folder is missing.".into());
    }
    CacheCheck { ok: issues.is_empty(), issues }
}

#[command]
pub fn repair_cache(config: crate::config::Config) -> Result<(), String> {
    let Some(root) = cache_root(&config) else {
        return Err("Cache folder is not set.".into());
    };
    // Delete the created lists and shaders so they rebuild next run.
    for name in ["created-pipelines.bin", "created-shaders.bin", "quad-pipelines.txt", "drawn-pipelines.txt"] {
        let _ = fs::remove_file(root.join(name));
    }
    // Remove corrupt blob files (best effort).
    for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("blobs") {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
    Ok(())
}
