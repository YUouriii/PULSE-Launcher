//! Play Boost: before the game starts, close other open apps and stop a
//! fixed allowlist of non-essential services; when the game stops, the
//! stopped services restart.
//!
//! Apps are asked to close first (the same as clicking their close button),
//! then force-closed after a short wait, so their memory is actually freed
//! for the game instead of staying resident. Paused-only freezing keeps the
//! private working set in RAM, which is why apps must exit for the boost to
//! make a real difference. The title itself (and PULSE) is never touched.
//!
//! The services stopped are written beside `launcher-config.json` so a
//! launcher restarted after a crash (or after the game outlived it) can
//! still restart them: [`recover`] runs at every startup.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The state file, written beside `launcher-config.json`.
const STATE_FILE: &str = "boost-state.json";

/// Process names (lowercase, without `.exe`) that are never paused: the
/// shell and its infrastructure, input, audio, game overlays, and PULSE
/// itself. Windows-directory binaries are excluded separately by path.
pub(crate) const PROTECTED: &[&str] = &[
    "explorer", "dwm", "csrss", "smss", "winlogon", "wininit", "services", "svchost",
    "sihost", "taskhostw", "userinit", "ctfmon", "runtimebroker", "dllhost",
    "applicationframehost", "shellexperiencehost", "startmenuexperiencehost", "searchhost",
    "searchapp", "textinputhost", "lockapp", "shellhost", "audiodg", "fontdrvhost",
    "conhost", "gamebar", "gamebarhost", "msedgewebview2", "pulse", "pulse-launcher",
    "larp", "vodka", "vodka-launcher",
    // Audio and security tray helpers. Pausing them can mute the title or
    // silence the system even though their windows are never seen.
    "rtkauduservice64", "rtkngui64", "nvcontainer", "nvsphelper64",
    "securityhealthsystray",
];

/// Game core names used by [`recover`] to leave a boost alone while the
/// title is still running.
const GAME: &[&str] = &["pulse", "larp", "vodka"];

/// Services stopped while playing and restarted afterwards. Nothing outside
/// this list is ever touched. Stopping needs an elevated launcher; when
/// PULSE runs normally the list simply stays empty and the boost still
/// pauses apps.
pub(crate) const SERVICES: &[&str] = &[
    "WSearch", "SysMain", "Spooler", "DiagTrack", "TrkWks", "wuauserv",
    "Fax", "SCardSvr", "WMPNetworkSvc", "RemoteRegistry",
];

/// One process from the system snapshot: what [`plan`] decides on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub pid: u32,
    pub parent: u32,
    /// Lowercase image name without the extension.
    pub name: String,
    /// The image lives inside the Windows directory.
    pub windows: bool,
    /// The process owns a top-level window the user can see.
    pub visible: bool,
}

/// What is left to undo from a boost: processes an older build paused and
/// services that were stopped. New boosts close apps, so they record only
/// services. Field defaults keep an older or partial file restorable.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    pids: Vec<u32>,
    services: Vec<String>,
}

/// `root` and everything it started, such as our WebView2 processes.
fn descendants(list: &[Entry], root: u32) -> BTreeSet<u32> {
    let mut found = BTreeSet::from([root]);
    let mut frontier = vec![root];
    while let Some(pid) = frontier.pop() {
        for entry in list {
            if entry.parent == pid && found.insert(entry.pid) {
                frontier.push(entry.pid);
            }
        }
    }
    found
}

/// PULSE's own tree and every ancestor: our WebView2 children, the game we
/// are about to start, and the shell path that reached us. Never paused.
fn own_tree(list: &[Entry]) -> BTreeSet<u32> {
    let by_pid: BTreeMap<u32, &Entry> = list.iter().map(|e| (e.pid, e)).collect();
    let mut own = descendants(list, std::process::id());
    // Ancestors only; other children of the shell stay pausable.
    let mut next = by_pid.get(&std::process::id()).map(|entry| entry.parent);
    while let Some(pid) = next {
        if !own.insert(pid) {
            break;
        }
        next = by_pid.get(&pid).map(|entry| entry.parent);
    }
    own
}

/// The close list: apps the user can see, plus the processes they started.
///
/// Only a process with a visible top-level window is an "app"; tray and
/// service helpers stay untouched even when they own a hidden window. A
/// visible app's other processes (browser renderers, editor helpers) are
/// closed with it so the whole app exits and releases its memory. The shell,
/// anything a Windows service hosts, anything inside the Windows directory,
/// PULSE's own tree and its ancestors are never paused.
pub(crate) fn plan(list: &[Entry], own: &BTreeSet<u32>) -> Vec<u32> {
    let by_pid: BTreeMap<u32, &Entry> = list.iter().map(|e| (e.pid, e)).collect();
    let mut roots = BTreeSet::new();
    for entry in list {
        if own.contains(&entry.pid)
            || entry.windows
            || !entry.visible
            || PROTECTED.contains(&entry.name.as_str())
        {
            continue;
        }
        // A parent chain that reaches services.exe or svchost.exe belongs
        // to a hosted service, not to an interactive app.
        if !hosted(&by_pid, entry.pid) {
            roots.insert(entry.pid);
        }
    }
    let mut pause = Vec::new();
    for entry in list {
        if own.contains(&entry.pid) || entry.windows || PROTECTED.contains(&entry.name.as_str()) {
            continue;
        }
        // Pause the app if it is a visible root or started by one.
        let mut cursor = by_pid.get(&entry.pid).copied();
        let mut seen = BTreeSet::new();
        while let Some(current) = cursor {
            if !seen.insert(current.pid) || current.name == "services" || current.name == "svchost" {
                break;
            }
            if roots.contains(&current.pid) {
                pause.push(entry.pid);
                break;
            }
            cursor = by_pid.get(&current.parent).copied();
        }
    }
    pause.sort_unstable();
    pause
}

/// The ancestor chain reaches a service host.
fn hosted(by_pid: &BTreeMap<u32, &Entry>, pid: u32) -> bool {
    let mut cursor = by_pid.get(&pid).copied();
    let mut seen = BTreeSet::new();
    while let Some(entry) = cursor {
        if !seen.insert(entry.pid) {
            break;
        }
        if entry.name == "services" || entry.name == "svchost" {
            return true;
        }
        cursor = by_pid.get(&entry.parent).copied();
    }
    false
}

/// Close other apps and stop the service allowlist. Call right before the
/// game starts; the returned note explains what happened in the Logs view.
pub fn apply(base: &Path) -> anyhow::Result<String> {
    let Some(list) = entries() else {
        anyhow::bail!("not available on this platform");
    };
    // A game from a previous launcher run still holds the boost.
    anyhow::ensure!(!game_running(&list), "another game session is still running");
    // Undo a leftover boost first so leftover services (or apps an older
    // build paused) are never forgotten.
    let _ = restore(base);
    let carried: State = std::fs::read(base.join(STATE_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let own = own_tree(&list);
    let name_of = |pid: u32| {
        list.iter()
            .find(|e| e.pid == pid)
            .map_or_else(String::new, |e| e.name.clone())
    };
    let targets = plan(&list, &own);
    close_apps(&targets);
    let names: BTreeSet<String> = targets
        .iter()
        .filter(|&&pid| !alive(pid))
        .map(|&pid| name_of(pid))
        .filter(|name| !name.is_empty())
        .collect();
    let mut services = stop_services();
    for name in carried.services {
        if !services.contains(&name) {
            services.push(name);
        }
    }
    let leftover_pids: Vec<u32> = carried.pids;
    if names.is_empty() && services.is_empty() && leftover_pids.is_empty() {
        return Ok("Play Boost: nothing to close".into());
    }
    let state = State {
        pids: leftover_pids,
        services: services.clone(),
    };
    if !services.is_empty() || !state.pids.is_empty() {
        let bytes = serde_json::to_vec_pretty(&state)?;
        if let Err(error) = crate::settings::atomic_write(&base.join(STATE_FILE), &bytes) {
            // Without the record stopped services could not be restarted: undo now.
            for name in &services {
                start_service(name);
            }
            return Err(error);
        }
    }
    let shown = names.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(6);
    let apps = if shown.is_empty() {
        String::new()
    } else {
        format!(" ({shown}{})", if more > 0 { format!(" +{more}") } else { String::new() })
    };
    let stopped = if services.is_empty() {
        String::new()
    } else {
        format!(" ({})", services.join(", "))
    };
    Ok(format!(
        "Play Boost: closed {} app(s){apps} and stopped {} service(s){stopped}. Memory is free for the game.",
        names.len(),
        services.len(),
    ))
}

/// Release the minimized launcher's pages, including its WebView2
/// processes. They fault back in when the window is restored.
pub fn trim_launcher() {
    let root = std::process::id();
    match entries() {
        Some(list) => {
            for pid in descendants(&list, root) {
                trim(pid);
            }
        }
        None => trim(root),
    }
}

/// Undo the boost: resume every paused app, restart every stopped service.
/// `None` when there was nothing to undo.
///
/// The record is kept for anything that could not be resumed or restarted,
/// so the next startup retries it instead of leaving an app frozen.
pub fn restore(base: &Path) -> Option<String> {
    let path = base.join(STATE_FILE);
    let bytes = std::fs::read(&path).ok()?;
    let state: State = serde_json::from_slice(&bytes).unwrap_or_default();
    if state.pids.is_empty() && state.services.is_empty() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    let mut resumed = 0;
    let mut gone = 0;
    let mut stuck = Vec::new();
    for &pid in &state.pids {
        match resume(pid) {
            Outcome::Resumed => resumed += 1,
            Outcome::Gone => gone += 1,
            Outcome::Stuck => stuck.push(pid),
        }
    }
    let mut restarted = 0;
    let mut failed = Vec::new();
    for name in &state.services {
        if start_service(name) {
            restarted += 1;
        } else {
            failed.push(name.clone());
        }
    }
    let leftover = State {
        pids: stuck,
        services: failed.clone(),
    };
    if leftover.pids.is_empty() && leftover.services.is_empty() {
        let _ = std::fs::remove_file(&path);
    } else if let Ok(bytes) = serde_json::to_vec_pretty(&leftover) {
        let _ = crate::settings::atomic_write(&path, &bytes);
    }
    let mut note = format!("Play Boost: resumed {resumed} app process(es)");
    if gone > 0 {
        note.push_str(&format!(", {gone} had already exited"));
    }
    if !leftover.pids.is_empty() {
        note.push_str(&format!(
            ", {} still suspended (will retry at next start)",
            leftover.pids.len()
        ));
    }
    note.push_str(&format!(
        "; restarted {restarted} of {} service(s)",
        state.services.len()
    ));
    if !failed.is_empty() {
        note.push_str(&format!(". Start {} again if you need it", failed.join(", ")));
    }
    Some(note)
}

/// Whether the title (or its core) is running besides this launcher.
fn game_running(list: &[Entry]) -> bool {
    list.iter().any(|e| GAME.contains(&e.name.as_str()) && e.pid != std::process::id())
}

/// Called at launcher startup: undo a boost left behind by a crash, but
/// leave it alone while the game is still running so the title keeps the
/// memory to itself until it exits.
pub fn recover(base: &Path) {
    if !base.join(STATE_FILE).is_file() {
        return;
    }
    if entries().is_some_and(|list| game_running(&list)) {
        return;
    }
    let _ = restore(base);
}

#[cfg(windows)]
fn entries() -> Option<Vec<Entry>> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let visible = window_pids();
    let mut list = Vec::new();
    let mut raw = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snapshot, &mut raw) }.is_ok();
    while ok {
        let name = String::from_utf16_lossy(&raw.szExeFile)
            .trim_end_matches('\0')
            .to_ascii_lowercase();
        list.push(Entry {
            pid: raw.th32ProcessID,
            parent: raw.th32ParentProcessID,
            name: name
                .strip_suffix(".exe")
                .map_or(name.clone(), |s| s.to_owned()),
            windows: image_path(raw.th32ProcessID)
                .is_some_and(|path| is_under_windows(&path)),
            visible: visible.contains(&raw.th32ProcessID),
        });
        ok = unsafe { Process32NextW(snapshot, &mut raw) }.is_ok();
    }
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(snapshot) };
    Some(list)
}

/// PIDs that own a visible top-level window with no owner: the apps the
/// person is actually using. Tray helpers, hidden windows and tooltips are
/// left out.
#[cfg(windows)]
fn window_pids() -> BTreeSet<u32> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
    };
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        // SAFETY: the caller passes a live `BTreeSet<u32>` for the duration.
        let pids = unsafe { &mut *(lparam.0 as *mut BTreeSet<u32>) };
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let owned = matches!(
            unsafe { GetWindow(hwnd, GW_OWNER) },
            Ok(owner) if !owner.0.is_null()
        );
        if visible && !owned {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 {
                pids.insert(pid);
            }
        }
        true.into()
    }
    let mut pids = BTreeSet::new();
    // SAFETY: the callback only writes through the pointer we pass it.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut pids as *mut _ as isize)) };
    pids
}

#[cfg(windows)]
fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let queried = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    queried.then(|| {
        let text = String::from_utf16_lossy(&buffer[..len as usize]);
        std::path::PathBuf::from(text)
    })
}

#[cfg(windows)]
fn is_under_windows(path: &std::path::Path) -> bool {
    let Some(dir) = std::env::var_os("SystemRoot").map(std::path::PathBuf::from) else {
        return false;
    };
    path.starts_with(dir)
}

// ntdll always exports these two; the `windows` crate bindings do not
// include them, so declare them here.
#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "C" {
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

/// `0xC00000A3`: resuming a process nobody paused, such as one that exited.
#[cfg(windows)]
const STATUS_SUSPEND_COUNT_EXCEEDED: i32 = 0xC00000A3u32 as i32;

/// Ask every target app to close, wait a short moment for it to save and
/// exit, then force-close whatever is left so its memory is actually freed.
#[cfg(windows)]
fn close_apps(targets: &[u32]) {
    if targets.is_empty() {
        return;
    }
    for &pid in targets {
        close_windows(pid);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
    loop {
        if !targets.iter().any(|&pid| alive(pid)) {
            return;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(75));
    }
    for &pid in targets {
        if alive(pid) {
            terminate(pid);
        }
    }
    // Give the kernel a moment to release the address space.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while std::time::Instant::now() < deadline && targets.iter().any(|&pid| alive(pid)) {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

#[cfg(windows)]
fn close_windows(pid: u32) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        // SAFETY: lparam is the pid we pass below, a plain u32 value.
        let want = lparam.0 as u32;
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == want {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        true.into()
    }
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(pid as isize)) };
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn terminate(pid: u32) {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
        let _ = unsafe { TerminateProcess(handle, 1) };
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    }
}

/// What happened when a paused process was asked to resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// It was resumed (or was never suspended).
    Resumed,
    /// It exited while the boost was active.
    Gone,
    /// It still exists but could not be resumed yet.
    Stuck,
}

#[cfg(windows)]
fn resume(pid: u32) -> Outcome {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME,
    };
    let Some(handle) = (unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) }).ok() else {
        // Distinguish a process that exited from one we may not touch.
        return match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(probe) => {
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(probe) };
                Outcome::Stuck
            }
            Err(_) => Outcome::Gone,
        };
    };
    // SAFETY: an opened process handle with suspend rights.
    let status = unsafe { NtResumeProcess(handle.0) };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    // A process that exited while paused resumes nothing; that is success.
    if status >= 0 || status == STATUS_SUSPEND_COUNT_EXCEEDED {
        Outcome::Resumed
    } else {
        Outcome::Stuck
    }
}

#[cfg(not(windows))]
fn resume(_pid: u32) -> Outcome {
    Outcome::Gone
}

#[cfg(windows)]
fn trim(pid: u32) {
    use windows::Win32::System::Threading::{
        OpenProcess, SetProcessWorkingSetSize, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SET_QUOTA,
    };
    if let Ok(handle) = unsafe {
        OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
    } {
        // (0, 0) empties the working set; the pages fault back on demand.
        let _ = unsafe { SetProcessWorkingSetSize(handle, 0, 0) };
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    }
}

#[cfg(windows)]
fn stop_services() -> Vec<String> {
    use windows::Win32::System::Services::{
        ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
        SERVICE_STATUS, SERVICE_STOP,
    };
    let Some(scm) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }).ok() else {
        // Not elevated: apps still pause, services stay untouched.
        return Vec::new();
    };
    let mut stopped = Vec::new();
    for name in SERVICES {
        let Ok(handle) = (unsafe {
            OpenServiceW(
                scm,
                windows::core::PCWSTR::from_raw(to_wide(name).as_ptr()),
                SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START,
            )
        }) else {
            continue;
        };
        let mut status = SERVICE_STATUS::default();
        let running = unsafe { QueryServiceStatus(handle, &mut status) }.is_ok()
            && status.dwCurrentState == SERVICE_RUNNING;
        if running
            && unsafe { ControlService(handle, SERVICE_CONTROL_STOP, &mut status) }.is_ok()
        {
            // Confirm it actually left RUNNING before claiming it stopped.
            let mut left = false;
            for _ in 0..20 {
                let mut now = SERVICE_STATUS::default();
                if unsafe { QueryServiceStatus(handle, &mut now) }.is_ok()
                    && now.dwCurrentState != SERVICE_RUNNING
                {
                    left = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if left {
                stopped.push((*name).to_owned());
            }
        }
        let _ = unsafe { windows::Win32::System::Services::CloseServiceHandle(handle) };
    }
    let _ = unsafe { windows::Win32::System::Services::CloseServiceHandle(scm) };
    stopped
}

#[cfg(windows)]
fn start_service(name: &str) -> bool {
    use windows::Win32::System::Services::{
        OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, StartServiceW, SERVICE_QUERY_STATUS,
        SERVICE_START,
    };
    let Ok(scm) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }) else {
        return false;
    };
    let handle = unsafe {
        OpenServiceW(
            scm,
            windows::core::PCWSTR::from_raw(to_wide(name).as_ptr()),
            SERVICE_QUERY_STATUS | SERVICE_START,
        )
    };
    let _ = unsafe { windows::Win32::System::Services::CloseServiceHandle(scm) };
    let Ok(handle) = handle else {
        return false;
    };
    let started = unsafe { StartServiceW(handle, None) }.is_ok();
    let _ = unsafe { windows::Win32::System::Services::CloseServiceHandle(handle) };
    started
}

#[cfg(windows)]
fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(not(windows))]
fn entries() -> Option<Vec<Entry>> {
    None
}

#[cfg(not(windows))]
fn close_apps(_targets: &[u32]) {}

#[cfg(not(windows))]
fn alive(_pid: u32) -> bool {
    false
}

#[cfg(not(windows))]
fn trim(_pid: u32) {}

#[cfg(not(windows))]
fn stop_services() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
fn start_service(_name: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pid: u32, parent: u32, name: &str, windows: bool) -> Entry {
        Entry {
            pid,
            parent,
            name: name.to_owned(),
            windows,
            visible: false,
        }
    }

    /// The same entry as an app with a visible top-level window.
    fn shown(entry: Entry) -> Entry {
        Entry {
            visible: true,
            ..entry
        }
    }

    #[test]
    fn plan_closes_user_apps_only() {
        let list = vec![
            entry(1, 0, "system", true),
            entry(2, 1, "services", true),
            entry(3, 2, "svchost", true),
            entry(4, 3, "audiodg", true),
            shown(entry(5, 1, "explorer", true)),
            shown(entry(6, 5, "brave", false)),
            entry(7, 6, "brave", false),
            shown(entry(8, 5, "spotify", false)),
            shown(entry(9, 2, "nvcontainer", true)),
            entry(10, 9, "overlay", false),
        ];
        // The launcher is 11, started by the shell (5).
        let own = BTreeSet::from([11, 5, 12]);
        assert_eq!(plan(&list, &own), vec![6, 7, 8]);
    }

    #[test]
    fn plan_leaves_hidden_tray_helpers_alone() {
        let list = vec![
            entry(5, 1, "explorer", true),
            entry(40, 5, "rtkauduservice64", false),
            entry(41, 5, "securityhealthsystray", false),
            entry(42, 5, "updater", false),
        ];
        let own = BTreeSet::from([1]);
        assert!(plan(&list, &own).is_empty());
    }

    #[test]
    fn plan_never_touches_windows_directory_binaries() {
        let list = vec![
            shown(entry(20, 5, "notepad", true)),
            shown(entry(21, 5, "mspaint", false)),
        ];
        let own = BTreeSet::from([1]);
        assert_eq!(plan(&list, &own), vec![21]);
    }

    #[cfg(windows)]
    #[test]
    fn plan_protects_the_game_core_by_name() {
        let list = vec![
            shown(entry(30, 5, "pulse", false)),
            shown(entry(31, 5, "robloxplayerbeta", false)),
        ];
        let own = BTreeSet::from([1]);
        assert_eq!(plan(&list, &own), vec![31]);
    }

    #[test]
    fn own_tree_keeps_ancestors_and_descendants_but_not_siblings() {
        let me = std::process::id();
        let list = vec![
            entry(1, 0, "system", true),
            entry(5, 1, "explorer", true),
            entry(me, 5, "pulse-launcher", false),
            entry(77, me, "msedgewebview2", false),
            entry(78, 77, "msedgewebview2", false),
            entry(9, 5, "brave", false),
        ];
        let own = own_tree(&list);
        // Every ancestor is protected too: never pause the shell or system.
        assert!(own.contains(&me) && own.contains(&5) && own.contains(&1));
        assert!(own.contains(&77) && own.contains(&78));
        assert!(!own.contains(&9));
        assert_eq!(descendants(&list, me), BTreeSet::from([me, 77, 78]));
    }

    #[test]
    fn state_round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = State {
            pids: vec![100, 200],
            services: vec!["WSearch".into()],
        };
        let bytes = serde_json::to_vec_pretty(&state).unwrap();
        crate::settings::atomic_write(&dir.path().join(STATE_FILE), &bytes).unwrap();
        let read: State = serde_json::from_slice(
            &std::fs::read(dir.path().join(STATE_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(read.pids, state.pids);
        assert_eq!(read.services, state.services);
    }

    #[test]
    fn restore_ignores_a_foreign_or_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        assert!(restore(dir.path()).is_none());
        std::fs::write(dir.path().join(STATE_FILE), b"{}").unwrap();
        // Missing fields default; the empty state has nothing to undo.
        assert!(restore(dir.path()).is_none());
    }

    #[test]
    fn services_allowlist_is_fixed_and_safe() {
        for name in SERVICES {
            assert!(
                !name.is_empty() && name.len() < 32,
                "service names stay short: {name}"
            );
        }
        assert_eq!(SERVICES.len(), 10);
    }
}
