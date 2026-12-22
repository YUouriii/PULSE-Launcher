use crate::config::{Config, GAME_EXE, Paths};
use std::{
    env,
    path::{Path, PathBuf},
};
/// Use the Windows display language, which may differ from the regional format.
pub fn system_language() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
        let mut name = [0u16; 85];
        // SAFETY: the default sort ID is zero. The binding supplies the buffer length.
        let n =
            unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), 0) };
        if n > 1 {
            return String::from_utf16(&name[..n as usize - 1]).ok();
        }
    }
    None
}

pub fn initial(base: &Path) -> Config {
    let from_env = |key| {
        env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let cwd = env::current_dir().ok();
    let launcher = env::current_exe().ok();
    let beside = launcher.as_deref().and_then(Path::parent);
    let game_dir = from_env("LARP_GAME_DIR")
        .or_else(|| {
            [cwd.as_deref(), beside, beside.and_then(Path::parent)]
                .into_iter()
                .flatten()
                .find(|dir| dir.join(GAME_EXE).is_file())
                .map(Path::to_owned)
        })
        .unwrap_or_default();
    let larp_exe = [beside, cwd.as_deref(), Some(game_dir.as_path())]
        .into_iter()
        .flatten()
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| {
            [
                dir.join("pulse.exe"),
                dir.join("bin").join("pulse.exe"),
                dir.join("vodka.exe"),
                dir.join("bin").join("vodka.exe"),
                dir.join("larp.exe"),
                dir.join("bin").join("larp.exe"),
            ]
        })
        .find(|file| file.is_file())
        .unwrap_or_default();
    let bindings = from_env("LARP_MNK_BINDINGS").unwrap_or_else(|| {
        let file = game_dir.join("bindings.ini");
        if file.is_absolute() && file.is_file() {
            file
        } else {
            PathBuf::new()
        }
    });
    let data_dir = from_env("LARP_DATA_DIR")
        .or_else(|| existing_subdir(&game_dir, "data"))
        .or_else(|| beside.and_then(|dir| existing_subdir(dir, "data")))
        .unwrap_or_else(|| base.join("data"));
    // A portable install keeps its cache beside the launcher (#709).
    let cache_dir = from_env("LARP_CACHE_DIR")
        .or_else(|| beside.and_then(|dir| existing_subdir(dir, "cache")))
        .unwrap_or_else(|| base.join("cache"));
    Config {
        paths: Paths {
            game_dir,
            larp_exe,
            larp_exe_user_selected: false,
            data_dir,
            bindings,
            cache_dir,
            shader_replace: from_env("LARP_SHADER_REPLACE").unwrap_or_default(),
            mods_dir: PathBuf::new(),
        },
        ..Config::default()
    }
}
/// `<dir>/<name>` when `dir` is absolute and already holds that folder:
/// the `data` and `cache` folders of a packaged or portable install.
pub(crate) fn existing_subdir(dir: &Path, name: &str) -> Option<PathBuf> {
    let sub = dir.join(name);
    (sub.is_absolute() && sub.is_dir()).then_some(sub)
}

pub(crate) fn save_candidates() -> Vec<(PathBuf, String)> {
    use std::fs;
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push((local.join("larp").join("data"), "LarpCity (AppData)".into()));
        for entry in fs::read_dir(&local).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(name.contains("larp") || name.contains("americas") || name.contains("gta")) {
                continue;
            }
            for sub in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                candidates.push((
                    sub.path().join("data"),
                    entry.file_name().to_string_lossy().into_owned(),
                ));
                for deeper in fs::read_dir(sub.path()).into_iter().flatten().flatten() {
                    candidates.push((
                        deeper.path().join("data"),
                        entry.file_name().to_string_lossy().into_owned(),
                    ));
                }
            }
        }
    }
    candidates
}

fn has_launcher_config(dir: &Path) -> bool {
    dir.join("launcher-config.json").is_file()
}

fn legacy_tauri_config_dirs() -> Vec<PathBuf> {
    // Previous Tauri identifiers: app.skuza.vodka and app.skuza.pulse.
    // Keep old config/log bases readable.
    let mut out = Vec::new();
    for var in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
            out.push(base.join("app.skuza.vodka"));
            out.push(base.join("app.skuza.pulse"));
        }
    }
    out
}

pub(crate) fn base_dir(
    launcher: &Path,
    fallback: impl FnOnce() -> anyhow::Result<PathBuf>,
) -> anyhow::Result<PathBuf> {
    use crate::{portable_directory, use_legacy_directory};
    let legacy = Path::new("F:/UserData/larp-launcher");
    let portable = launcher
        .parent()
        .map(Path::to_owned)
        .filter(|dir| portable_directory(dir));
    let base = if let Some(dir) = portable {
        dir
    } else if use_legacy_directory(legacy, cfg!(debug_assertions)) {
        legacy.to_owned()
    } else {
        let preferred = fallback()?;
        if has_launcher_config(&preferred) {
            preferred
        } else if let Some(old) = legacy_tauri_config_dirs().into_iter().find(|d| has_launcher_config(d)) {
            // Migration safety: keep using the existing PULSE config base; do not move/delete data.
            old
        } else {
            preferred
        }
    };
    Ok(base)
}

pub(crate) fn shader_dir(root: &Path) -> Option<PathBuf> {
    let source_shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    [root.join("shader-replace"), source_shaders]
        .into_iter()
        .find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        prev: Option<std::ffi::OsString>,
    }
    impl EnvGuard {
        fn set(key: &'static str, val: &Path) -> Self {
            let prev = std::env::var_os(key);
            // SAFETY: serialized by ENV mutex in tests.
            unsafe { std::env::set_var(key, val); }
            Self { key, prev }
        }
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(self.key, v),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    #[test]
    fn base_dir_prefers_legacy_tauri_config_when_new_is_empty() {
        let _lock = ENV.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let appdata = tmp.path().join("appdata");
        let local = tmp.path().join("local");
        let old = appdata.join("app.skuza.vodka");
        let new = appdata.join("app.yuouriii.pulse");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("launcher-config.json"), b"{}").unwrap();
        let _a = EnvGuard::set("APPDATA", &appdata);
        let _l = EnvGuard::set("LOCALAPPDATA", &local);

        let launcher = tmp.path().join("install").join("pulse-launcher.exe");
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        let resolved = base_dir(&launcher, || Ok(new.clone())).unwrap();
        assert_eq!(resolved, old);
    }

    #[test]
    fn base_dir_uses_new_when_it_already_has_config() {
        let _lock = ENV.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let appdata = tmp.path().join("appdata");
        let local = tmp.path().join("local");
        let old = appdata.join("app.skuza.pulse");
        let new = appdata.join("app.yuouriii.pulse");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("launcher-config.json"), b"{\"old\":true}").unwrap();
        std::fs::write(new.join("launcher-config.json"), b"{\"new\":true}").unwrap();
        let _a = EnvGuard::set("APPDATA", &appdata);
        let _l = EnvGuard::set("LOCALAPPDATA", &local);

        let launcher = tmp.path().join("install").join("pulse-launcher.exe");
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        let resolved = base_dir(&launcher, || Ok(new.clone())).unwrap();
        assert_eq!(resolved, new);
    }

    #[test]
    fn base_dir_falls_back_to_new_when_no_legacy_config_exists() {
        let _lock = ENV.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let appdata = tmp.path().join("appdata");
        let local = tmp.path().join("local");
        std::fs::create_dir_all(&appdata).unwrap();
        std::fs::create_dir_all(&local).unwrap();
        let new = appdata.join("app.yuouriii.pulse");
        let _a = EnvGuard::set("APPDATA", &appdata);
        let _l = EnvGuard::set("LOCALAPPDATA", &local);

        let launcher = tmp.path().join("install").join("pulse-launcher.exe");
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        let resolved = base_dir(&launcher, || Ok(new.clone())).unwrap();
        assert_eq!(resolved, new);
    }
}

pub(crate) use crate::config::validate_path as check_path;

pub(crate) use crate::config::migrate_core_exe as migrate_core;
