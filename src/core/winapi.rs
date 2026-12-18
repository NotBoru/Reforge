use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command as StdCommand;
use tokio::process::Command as TokioCommand;
use winreg::RegKey;
use winreg::enums::*;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub os_name: String,
    pub os_build: String,
    pub hostname: String,
    pub cpu_threads: usize,
    pub ram_total_gb: f64,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    pub is_admin: bool,
    pub winget_available: bool,
    pub winget_version: String,
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn hidden_std_cmd(program: &str) -> StdCommand {
    let mut cmd = StdCommand::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn hidden_tokio_cmd(program: &str) -> TokioCommand {
    let mut cmd = TokioCommand::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn relaunch_as_admin() -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy();
    let verb = to_wide("runas");
    let file = to_wide(&exe_str);

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    if (res as isize) > 32 {
        Ok(())
    } else {
        Err("UAC elevation was cancelled or denied.".to_string())
    }
}

/// Runs a full command line elevated through `cmd.exe /C`, waits, returns the exit code.
pub fn run_cmdline_elevated_wait(cmdline: &str) -> Result<u32, String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = to_wide("runas");
    let file = to_wide("cmd.exe");
    let params = to_wide(&format!("/C {cmdline}"));

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        return Err("UAC cancelled or elevated launch failed".to_string());
    }
    if info.hProcess.is_null() {
        return Ok(0);
    }
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
    }
    let mut code: u32 = 0;
    unsafe {
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    Ok(code)
}

pub fn is_system_dark_mode() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) =
        hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
    {
        if let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme") {
            return val == 0;
        }
    }
    true
}

pub fn detect_os_language_is_pt() -> bool {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    // Primary language ID 0x16 corresponds to Portuguese (pt-BR / pt-PT).
    (lang_id & 0x03FF) == 0x0016
}

pub fn hide_main_window() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, ShowWindow,
    };
    use windows_sys::core::BOOL;

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let pid = lparam as u32;
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == pid && IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
            1
        }
    }

    let pid = unsafe { GetCurrentProcessId() };
    unsafe {
        EnumWindows(Some(enum_cb), pid as LPARAM);
    }
}

/// Queries Windows Accessibility -> Animation Effects (`SPI_GETCLIENTAREAANIMATION`).
/// Returns `true` when the user has disabled OS animations (reduced motion).
pub fn is_reduced_motion_enabled() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animations_enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut animations_enabled as *mut i32 as *mut _,
            0,
        )
    };
    ok != 0 && animations_enabled == 0
}

/// Verifies a Windows executable or MSI Authenticode digital signature using native WinVerifyTrust.
pub fn verify_authenticode_signature(path: &std::path::Path) -> bool {
    use windows_sys::Win32::Security::WinTrust::{
        WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WinVerifyTrust,
    };
    use windows_sys::core::GUID;

    // WINTRUST_ACTION_GENERIC_VERIFY_V2 = {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let mut action_guid = GUID {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    let wide = to_wide(&path.to_string_lossy());
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };

    let mut data: WINTRUST_DATA = unsafe { std::mem::zeroed() };
    data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_NONE;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.Anonymous = WINTRUST_DATA_0 {
        pFile: &mut file_info,
    };
    data.dwStateAction = WTD_STATEACTION_VERIFY;

    let status = unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action_guid,
            &mut data as *mut _ as *mut _,
        )
    };

    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        let _ = WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action_guid,
            &mut data as *mut _ as *mut _,
        );
    }

    status == 0
}

pub fn apply_dwm_titlebar_theme(dark: bool, rgb: (u8, u8, u8)) {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GCLP_HBRBACKGROUND, GetWindowThreadProcessId, IsWindowVisible,
        SetClassLongPtrW,
    };
    use windows_sys::core::BOOL;

    static BG_BRUSH: AtomicIsize = AtomicIsize::new(0);

    struct Payload {
        pid: u32,
        dark: BOOL,
        caption_color: u32,
        brush: isize,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let data = &*(lparam as *const Payload);
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == data.pid && IsWindowVisible(hwnd) != 0 {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    20,
                    &data.dark as *const BOOL as *const _,
                    std::mem::size_of::<BOOL>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    35,
                    &data.caption_color as *const u32 as *const _,
                    std::mem::size_of::<u32>() as u32,
                );
                if data.brush != 0 {
                    SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, data.brush);
                }
            }
            1
        }
    }

    let caption_color: u32 = ((rgb.2 as u32) << 16) | ((rgb.1 as u32) << 8) | (rgb.0 as u32);
    let new_brush = unsafe { CreateSolidBrush(caption_color) as isize };

    let payload = Payload {
        pid: unsafe { GetCurrentProcessId() },
        dark: if dark { 1 } else { 0 },
        caption_color,
        brush: new_brush,
    };

    unsafe {
        EnumWindows(Some(enum_cb), &payload as *const Payload as LPARAM);
    }

    let prev = BG_BRUSH.swap(new_brush, Ordering::Relaxed);
    if prev != 0 {
        unsafe {
            DeleteObject(prev as *mut _);
        }
    }
}

pub fn query_recycle_bin() -> (u64, u64) {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};

    unsafe {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        if SHQueryRecycleBinW(std::ptr::null(), &mut info) == 0 {
            (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
        } else {
            (0, 0)
        }
    }
}

pub fn empty_recycle_bin() -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
    };

    let hr = unsafe {
        SHEmptyRecycleBinW(
            std::ptr::null_mut(),
            std::ptr::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    // S_OK (0) or E_UNEXPECTED (already empty on some builds)
    if hr == 0 || hr == -2147418113 {
        Ok(())
    } else {
        Err(format!("SHEmptyRecycleBinW failed (0x{:08X})", hr as u32))
    }
}

pub fn flush_dns_cache() -> Result<(), String> {
    let out = hidden_std_cmd("ipconfig")
        .args(["/flushdns"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub async fn create_restore_point(label: &str) -> Result<String, String> {
    if !is_elevated() {
        return Err(
            "Administrator privileges are required to create a System Restore Point.".into(),
        );
    }
    let safe_label = label.replace('\'', "");
    let script = format!(
        "Enable-ComputerRestore -Drive \"$env:SystemDrive\\\" -ErrorAction SilentlyContinue; \
         Checkpoint-Computer -Description '{safe_label}' -RestorePointType 'MODIFY_SETTINGS' -ErrorAction Stop"
    );
    let output = hidden_tokio_cmd("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .output()
        .await
        .map_err(|e| e.to_string())?;

    if output.status.success() {
        Ok("System Restore Point created.".into())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("1440") || stderr.to_lowercase().contains("frequency") {
            Err("Windows allows one restore point every 24h by default (a recent restore point already exists).".into())
        } else if stderr.is_empty() {
            Err("Failed to create System Restore Point.".into())
        } else {
            Err(stderr
                .lines()
                .next()
                .unwrap_or("Restore point error")
                .to_string())
        }
    }
}

pub fn open_folder_in_explorer(path: &str) {
    let _ = hidden_std_cmd("explorer").arg(path).spawn();
}

pub fn open_url(url: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op = to_wide("open");
    let target = to_wide(url);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn collect_system_info() -> SystemInfo {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (os_name, os_build) = hklm
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
        .map(|k| {
            let prod: String = k
                .get_value("ProductName")
                .unwrap_or_else(|_| "Windows".into());
            let build: String = k.get_value("CurrentBuild").unwrap_or_default();
            let ubr: u32 = k.get_value("UBR").unwrap_or(0);
            let build_num: u32 = build.parse().unwrap_or(0);
            let nice_name = if build_num >= 22000 && prod.contains("Windows 10") {
                prod.replace("Windows 10", "Windows 11")
            } else {
                prod
            };
            let full_build = if ubr > 0 {
                format!("{build}.{ubr}")
            } else {
                build
            };
            (nice_name, full_build)
        })
        .unwrap_or_else(|_| ("Windows".into(), String::new()));

    let hostname = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);

    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        dwMemoryLoad: 0,
        ullTotalPhys: 0,
        ullAvailPhys: 0,
        ullTotalPageFile: 0,
        ullAvailPageFile: 0,
        ullTotalVirtual: 0,
        ullAvailVirtual: 0,
        ullAvailExtendedVirtual: 0,
    };
    let ram_total_gb = unsafe {
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0)
        } else {
            0.0
        }
    };

    let root = to_wide("C:\\");
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;
    unsafe {
        let _ = GetDiskFreeSpaceExW(
            root.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        );
    }

    let (winget_available, winget_version) =
        match hidden_std_cmd("winget").arg("--version").output() {
            Ok(out) if out.status.success() => {
                let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
                (true, v)
            }
            _ => (false, String::new()),
        };

    SystemInfo {
        os_name,
        os_build,
        hostname,
        cpu_threads,
        ram_total_gb,
        disk_free_bytes: free_avail,
        disk_total_bytes: total_bytes,
        is_admin: is_elevated(),
        winget_available,
        winget_version,
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_speed(bps: f64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if bps >= MB {
        format!("{:.1} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.0} KB/s", bps / KB)
    } else {
        "0 KB/s".into()
    }
}
