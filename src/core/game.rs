//! Game Boost: end-to-end process tuning for a running game.
//!
//! Applies high process priority, the GPU high-performance preference, disables
//! fullscreen optimizations for the game executable, turns Game Mode on and drops
//! Game DVR capture. Registry changes are read by Windows when the game starts,
//! so the game must be restarted after the first boost.

use crate::core::specs;
use std::collections::HashSet;
use winreg::RegKey;
use winreg::enums::*;

const GPU_PREF: &str = "GpuPreference=2;";
const FSO_OFF: &str = "~ DISABLEDXMAXIMIZEDWINDOWEDMODE";

#[derive(Debug, Clone)]
pub struct GameCandidate {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
}

pub fn list_candidates() -> Vec<GameCandidate> {
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };

    let mut seen_pids: HashSet<u32> = HashSet::new();

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        unsafe {
            let out = &mut *(lparam as *mut Vec<GameCandidate>);
            if IsWindowVisible(hwnd) == 0 || GetWindowTextLengthW(hwnd) <= 0 {
                return 1;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }

            let mut title_buf = [0u16; 256];
            let title_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
            if title_len <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
            if title == "Program Manager" || title == "Windows Input Experience" {
                return 1;
            }

            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return 1;
            }
            let mut path_buf = [0u16; 1024];
            let mut size = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, path_buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok == 0 {
                return 1;
            }
            let exe_path = String::from_utf16_lossy(&path_buf[..size as usize]);
            let lower = exe_path.to_lowercase();
            if lower.contains(r"\windows\system32\")
                || lower.contains(r"\windows\explorer.exe")
                || lower.contains("reforge.exe")
            {
                return 1;
            }
            let name = std::path::Path::new(&exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&title)
                .to_string();
            out.push(GameCandidate {
                pid,
                name,
                exe_path,
            });
            1
        }
    }

    let mut list: Vec<GameCandidate> = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_cb),
            &mut list as *mut Vec<GameCandidate> as LPARAM,
        );
    }

    list.retain(|c| seen_pids.insert(c.pid));
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    list.truncate(24);
    list
}

fn set_priority(pid: u32, class: u32) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SET_INFORMATION, SetPriorityClass,
    };

    let handle = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err("OpenProcess failed (run as Administrator)".into());
    }
    let ok = unsafe { SetPriorityClass(handle, class) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 {
        Err("SetPriorityClass failed".into())
    } else {
        Ok(())
    }
}

fn set_string(hive: &RegKey, path: &str, name: &str, value: &str) -> Result<(), String> {
    let (key, _) = hive
        .create_subkey(path)
        .map_err(|e| format!("registry open failed: {e}"))?;
    key.set_value(name, &value.to_string())
        .map_err(|e| format!("registry write failed: {e}"))
}

fn set_dword(path: &str, name: &str, value: u32) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.create_subkey(path)
        .and_then(|(key, _)| key.set_value(name, &value))
        .is_ok()
}

/// Opts the process out of EcoQoS / power throttling so the scheduler keeps it on
/// performance cores at full clock. No-op on systems that do not support it.
fn exempt_power_throttling(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_SET_INFORMATION, ProcessPowerThrottling,
        SetProcessInformation,
    };

    let handle = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    let ok = unsafe {
        SetProcessInformation(
            handle,
            ProcessPowerThrottling,
            &state as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    unsafe {
        CloseHandle(handle);
    }
    ok != 0
}

fn set_timer_resolution(ms: u32) -> bool {
    use windows_sys::Win32::Media::timeBeginPeriod;
    unsafe { timeBeginPeriod(ms) == 0 }
}

/// Applies the full game boost bundle. Returns a short list of what was applied.
pub fn boost_game(pid: u32, exe_path: &str) -> Result<Vec<String>, String> {
    use windows_sys::Win32::System::Threading::HIGH_PRIORITY_CLASS;

    let mut applied = Vec::new();
    let mut priority_err: Option<String> = None;

    match set_priority(pid, HIGH_PRIORITY_CLASS) {
        Ok(()) => applied.push("High process priority".to_string()),
        Err(e) => priority_err = Some(e),
    }

    if exempt_power_throttling(pid) {
        applied.push("Power throttling exemption".to_string());
    }
    if set_timer_resolution(1) {
        applied.push("Timer resolution: 1 ms".to_string());
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if set_string(
        &hkcu,
        r"Software\Microsoft\DirectX\UserGpuPreferences",
        exe_path,
        GPU_PREF,
    )
    .is_ok()
    {
        applied.push("Discrete GPU preference".to_string());
    }
    if set_string(
        &hkcu,
        r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
        exe_path,
        FSO_OFF,
    )
    .is_ok()
    {
        applied.push("Fullscreen optimizations off".to_string());
    }
    if set_dword(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1)
        && set_dword(r"Software\Microsoft\GameBar", "AllowAutoGameMode", 1)
    {
        applied.push("Game Mode on".to_string());
    }
    if set_dword(r"System\GameConfigStore", "GameDVR_Enabled", 0)
        && set_dword(
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "AppCaptureEnabled",
            0,
        )
    {
        applied.push("Game DVR off".to_string());
    }

    // Power plan and processor limits, when elevated.
    if let Ok(actions) = specs::apply_max_performance() {
        applied.push(format!("Power plan: {} settings", actions.len()));
    }

    if applied.is_empty() {
        return Err(priority_err.unwrap_or_else(|| "No boost action could be applied.".into()));
    }

    Ok(applied)
}

pub fn restore_game(pid: u32, exe_path: &str) -> Result<(), String> {
    use windows_sys::Win32::Media::timeEndPeriod;
    use windows_sys::Win32::System::Threading::NORMAL_PRIORITY_CLASS;

    let _ = set_priority(pid, NORMAL_PRIORITY_CLASS);
    unsafe {
        timeEndPeriod(1);
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for (path, ours) in [
        (r"Software\Microsoft\DirectX\UserGpuPreferences", GPU_PREF),
        (
            r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers",
            FSO_OFF,
        ),
    ] {
        if let Ok(key) = hkcu.open_subkey_with_flags(path, KEY_READ | KEY_WRITE) {
            if let Ok(current) = key.get_value::<String, _>(exe_path) {
                if current == ours {
                    let _ = key.delete_value(exe_path);
                }
            }
        }
    }

    Ok(())
}
