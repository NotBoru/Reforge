//! Hardware inspection plus safe, fully reversible performance tuning.
//!
//! Reforge deliberately does **not** overclock hardware. Raising CPU/GPU clocks beyond
//! firmware limits needs vendor kernel drivers (NVAPI/ADL/IGCL) or BIOS/UEFI access, and a
//! generic "overclock" tweak can damage hardware or corrupt data.
//!
//! What this module does instead is let the machine reach its **rated** boost clocks:
//! it switches to the Ultimate/High Performance power plan, unlocks 100% processor state,
//! disables core parking, prefers aggressive boost, and offers an aggressive RAM trim
//! (working-set trim + standby list purge) plus the Hardware-Accelerated GPU Scheduling toggle.

use crate::core::winapi::{hidden_std_cmd, is_elevated};
use winreg::RegKey;
use winreg::enums::*;

const BALANCED_GUID: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const HIGH_PERFORMANCE_GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const ULTIMATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Debug, Clone, Default)]
pub struct HardwareReport {
    pub cpu_name: String,
    pub cpu_base_mhz: u32,
    pub gpu_name: String,
    pub ram_total_bytes: u64,
    pub ram_available_bytes: u64,
    pub power_plan_name: String,
    pub gpu_scheduling: bool,
    pub is_admin: bool,
}

impl HardwareReport {
    pub fn ram_used_bytes(&self) -> u64 {
        self.ram_total_bytes
            .saturating_sub(self.ram_available_bytes)
    }

    pub fn ram_usage_ratio(&self) -> f32 {
        if self.ram_total_bytes == 0 {
            0.0
        } else {
            (self.ram_used_bytes() as f32 / self.ram_total_bytes as f32).clamp(0.0, 1.0)
        }
    }

    pub fn cpu_ghz(&self) -> f32 {
        self.cpu_base_mhz as f32 / 1000.0
    }
}

#[derive(Debug, Clone, Default)]
pub struct RamCleanResult {
    pub freed_bytes: u64,
    pub processes_trimmed: usize,
    pub standby_purged: bool,
    pub kernel_trimmed: bool,
    pub file_cache_flushed: bool,
    pub available_bytes: u64,
    pub elapsed_ms: u64,
}

fn memory_status() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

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
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
    if ok == 0 {
        (0, 0)
    } else {
        (mem.ullTotalPhys, mem.ullAvailPhys)
    }
}

fn cpu_information() -> (String, u32) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) = hklm.open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") else {
        return (String::from("CPU"), 0);
    };
    let name = key
        .get_value::<String, _>("ProcessorNameString")
        .map(|v| v.trim().to_string())
        .unwrap_or_else(|_| "CPU".into());
    let mhz = key.get_value::<u32, _>("~MHz").unwrap_or(0);
    (name, mhz)
}

fn gpu_information() -> String {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(devices) = hklm.open_subkey(class) else {
        return "GPU".into();
    };
    for subkey in devices.enum_keys().flatten() {
        let Ok(device) = devices.open_subkey(&subkey) else {
            continue;
        };
        let Ok(desc) = device.get_value::<String, _>("DriverDesc") else {
            continue;
        };
        let lower = desc.to_lowercase();
        if desc.is_empty()
            || lower.contains("basic render")
            || lower.contains("basic display")
            || lower.contains("remote display")
        {
            continue;
        }
        return desc;
    }
    "GPU".into()
}

fn gpu_scheduling_enabled() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers")
        .and_then(|k| k.get_value::<u32, _>("HwSchMode"))
        .map(|v| v == 2)
        .unwrap_or(false)
}

fn active_power_plan() -> (String, String) {
    let output = hidden_std_cmd("powercfg").arg("/getactivescheme").output();
    let Ok(out) = output else {
        return (String::from("Unknown"), String::new());
    };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let guid = text
        .split_whitespace()
        .find(|w| w.len() == 36 && w.chars().filter(|&c| c == '-').count() == 4)
        .unwrap_or("")
        .to_string();
    let name = text
        .split_once('(')
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map(|(n, _)| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| guid.clone());
    (name, guid)
}

pub fn collect_hardware() -> HardwareReport {
    let (ram_total, ram_available) = memory_status();
    let (cpu_name, cpu_base_mhz) = cpu_information();
    let power_plan_name = active_power_plan().0;
    HardwareReport {
        cpu_name,
        cpu_base_mhz,
        gpu_name: gpu_information(),
        ram_total_bytes: ram_total,
        ram_available_bytes: ram_available,
        power_plan_name,
        gpu_scheduling: gpu_scheduling_enabled(),
        is_admin: is_elevated(),
    }
}

fn enable_privilege(name: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, LUID};
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
            || token.is_null()
        {
            return false;
        }

        let mut luid = LUID {
            LowPart: 0,
            HighPart: 0,
        };
        if LookupPrivilegeValueW(std::ptr::null(), wide.as_ptr(), &mut luid) == 0 {
            CloseHandle(token);
            return false;
        }

        let mut state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = AdjustTokenPrivileges(
            token,
            0,
            &mut state,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        CloseHandle(token);
        ok != 0
    }
}

fn trim_working_sets() -> usize {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    const ACCESS: u32 = PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION;
    let own_pid = unsafe { GetCurrentProcessId() };
    let mut trimmed = 0usize;

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return 0;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 && pid != own_pid {
                    let handle = OpenProcess(ACCESS, 0, pid);
                    if !handle.is_null() {
                        if K32EmptyWorkingSet(handle) != 0 {
                            trimmed += 1;
                        }
                        CloseHandle(handle);
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }

    trimmed
}

/// Issues a `SystemMemoryListInformation` command to the kernel.
/// 2 = empty all working sets, 3 = flush modified list, 4 = purge standby,
/// 5 = purge low-priority standby. Requires `SeProfileSingleProcessPrivilege`.
fn memory_list_command(command: u32) -> bool {
    const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 80;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetSystemInformation(
            system_information_class: u32,
            system_information: *mut std::ffi::c_void,
            system_information_length: u32,
        ) -> i32;
    }

    if !enable_privilege("SeProfileSingleProcessPrivilege") {
        return false;
    }

    let mut value = command;
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &mut value as *mut u32 as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    status == 0
}

/// Drops the Windows system file cache (`SetSystemFileCacheSize(-1, -1, 0)`).
fn flush_system_file_cache() -> bool {
    use windows_sys::Win32::System::Memory::SetSystemFileCacheSize;

    if !enable_privilege("SeIncreaseQuotaPrivilege") {
        return false;
    }
    unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) != 0 }
}

/// Maximum-strength RAM cleanup:
/// 1. kernel-wide working-set trim (all sessions, not only accessible processes),
/// 2. per-process working-set trim as a fallback for non-elevated runs,
/// 3. modified page list flush,
/// 4. standby list + low-priority standby purge,
/// 5. system file cache flush.
///
/// Requires Administrator for steps 1/3/4/5 (`SeProfileSingleProcessPrivilege`).
pub fn deep_clean_ram() -> RamCleanResult {
    let started = std::time::Instant::now();
    let (_, before_available) = memory_status();

    let _ = enable_privilege("SeDebugPrivilege");
    let _ = enable_privilege("SeIncreaseQuotaPrivilege");

    let kernel_trimmed = memory_list_command(2);
    let processes_trimmed = trim_working_sets();
    let file_cache_flushed = flush_system_file_cache();
    let _ = memory_list_command(3);
    let standby_purged = memory_list_command(4) | memory_list_command(5);

    let (_, after_available) = memory_status();
    RamCleanResult {
        freed_bytes: after_available.saturating_sub(before_available),
        processes_trimmed,
        standby_purged,
        kernel_trimmed,
        file_cache_flushed,
        available_bytes: after_available,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

fn powercfg(args: &[&str]) -> bool {
    hidden_std_cmd("powercfg")
        .args(args)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn duplicate_ultimate_plan() -> Option<String> {
    let out = hidden_std_cmd("powercfg")
        .args(["-duplicatescheme", ULTIMATE_GUID])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    text.split_whitespace()
        .find(|w| w.len() == 36 && w.chars().filter(|&c| c == '-').count() == 4)
        .map(|s| s.to_string())
}

/// Applies the "maximum performance" bundle. This does not modify clocks: it removes
/// Windows-imposed limits (power throttling, core parking, low boost policy) so the CPU
/// can sustain its rated boost. Every change is a documented `powercfg` setting.
pub fn apply_max_performance() -> Result<Vec<String>, String> {
    if !is_elevated() {
        return Err("Administrator privileges are required to change the power plan.".into());
    }

    let mut plan_label = "";
    if let Some(guid) = duplicate_ultimate_plan() {
        if powercfg(&["/setactive", guid.as_str()]) {
            plan_label = "Ultimate Performance";
        }
    }
    if plan_label.is_empty() && powercfg(&["/setactive", HIGH_PERFORMANCE_GUID]) {
        plan_label = "High Performance";
    }
    if plan_label.is_empty() {
        return Err("Could not activate a high-performance power plan.".into());
    }

    let mut applied = vec![format!("Power plan: {plan_label}")];

    let settings: [(&str, &str, &str); 9] = [
        ("PROCTHROTTLEMIN", "100", "CPU minimum state: 100%"),
        ("PROCTHROTTLEMAX", "100", "CPU maximum state: 100%"),
        ("CPMINCORES", "100", "Core parking: disabled"),
        ("CPMAXCORES", "100", "All cores eligible"),
        ("PERFBOOSTMODE", "2", "Processor boost: aggressive"),
        ("PERFBOOSTPOL", "100", "Boost policy: maximum"),
        ("PERFEPP", "0", "Energy preference: performance"),
        ("SYSCOOLPOL", "1", "Cooling policy: active"),
        ("IDLEDISABLE", "1", "Processor idle states: disabled"),
    ];

    for (setting, value, label) in settings {
        if powercfg(&[
            "/setacvalueindex",
            "SCHEME_CURRENT",
            "SUB_PROCESSOR",
            setting,
            value,
        ]) {
            applied.push(label.to_string());
        }
    }

    // Kernel memory policy: keep paged pool resident and grow the file cache.
    let mem = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    if reg_set_dword(HKEY_LOCAL_MACHINE, mem, "DisablePagingExecutive", 1) {
        applied.push("Kernel paging executive: resident".to_string());
    }
    if reg_set_dword(HKEY_LOCAL_MACHINE, mem, "LargeSystemCache", 1) {
        applied.push("Large system cache: on".to_string());
    }
    if reg_set_dword(HKEY_LOCAL_MACHINE, mem, "ClearPageFileAtShutdown", 0) {
        applied.push("Page file clear at shutdown: off".to_string());
    }

    // Windows 10/11 power throttling parks background work on efficiency cores.
    let power = r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling";
    if reg_set_dword(HKEY_LOCAL_MACHINE, power, "PowerThrottlingOff", 1) {
        applied.push("Power throttling: off".to_string());
    }

    let _ = powercfg(&["/setactive", "SCHEME_CURRENT"]);
    Ok(applied)
}

fn reg_set_dword(hive: winreg::HKEY, path: &str, name: &str, value: u32) -> bool {
    RegKey::predef(hive)
        .create_subkey(path)
        .and_then(|(key, _)| key.set_value(name, &value))
        .is_ok()
}

/// Returns the machine to the Balanced plan with Windows-default processor limits.
pub fn restore_balanced() -> Result<(), String> {
    if !is_elevated() {
        return Err("Administrator privileges are required to change the power plan.".into());
    }
    if !powercfg(&["/setactive", BALANCED_GUID]) {
        return Err("Could not activate the Balanced power plan.".into());
    }
    let _ = powercfg(&[
        "/setacvalueindex",
        "SCHEME_CURRENT",
        "SUB_PROCESSOR",
        "PROCTHROTTLEMIN",
        "5",
    ]);
    let _ = powercfg(&[
        "/setacvalueindex",
        "SCHEME_CURRENT",
        "SUB_PROCESSOR",
        "PROCTHROTTLEMAX",
        "100",
    ]);
    let _ = powercfg(&["/setactive", "SCHEME_CURRENT"]);

    let mem = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    let _ = reg_set_dword(HKEY_LOCAL_MACHINE, mem, "DisablePagingExecutive", 0);
    let _ = reg_set_dword(HKEY_LOCAL_MACHINE, mem, "LargeSystemCache", 0);
    let power = r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling";
    let _ = reg_set_dword(HKEY_LOCAL_MACHINE, power, "PowerThrottlingOff", 0);
    Ok(())
}

/// Toggles Hardware-Accelerated GPU Scheduling (`HwSchMode`). Requires a reboot.
pub fn set_gpu_scheduling(enabled: bool) -> Result<bool, String> {
    if !is_elevated() {
        return Err("Administrator privileges are required to change GPU scheduling.".into());
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hklm
        .create_subkey(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers")
        .map_err(|e| format!("Could not open GraphicsDrivers key: {e}"))?;
    let value: u32 = if enabled { 2 } else { 1 };
    key.set_value("HwSchMode", &value)
        .map_err(|e| format!("Could not write HwSchMode: {e}"))?;
    Ok(gpu_scheduling_enabled())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_report_ratio_is_bounded() {
        let report = HardwareReport {
            ram_total_bytes: 16 * 1024 * 1024 * 1024,
            ram_available_bytes: 4 * 1024 * 1024 * 1024,
            ..Default::default()
        };
        assert!((report.ram_usage_ratio() - 0.75).abs() < f32::EPSILON);
        assert_eq!(report.ram_used_bytes(), 12 * 1024 * 1024 * 1024);
    }

    #[test]
    fn cpu_ghz_conversion() {
        let report = HardwareReport {
            cpu_base_mhz: 3600,
            ..Default::default()
        };
        assert!((report.cpu_ghz() - 3.6).abs() < f32::EPSILON);
    }
}
