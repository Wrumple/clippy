//! Processes and the machine: what runs (CPU over a short sample, private memory, threads,
//! windows), one process in detail (path, command line with secrets masked, parents,
//! children, windows), and the system (CPU, memory, disks, battery, uptime).

use crate::private::{self, Proc};
use crate::util::{clip, redact_cmdline};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetProcessTimes, GetSystemTimes};

fn ft(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}

/// (kernel+user 100-ns ticks, private bytes, working set, created) for a pid.
fn sample(pid: u32) -> Option<(u64, u64, u64, u64)> {
    let h = private::open_query(pid)?;
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: out-pointers to locals.
    unsafe { GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) }.ok()?;
    let mut m = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized struct we own, passed as its base type.
    let _ = unsafe {
        GetProcessMemoryInfo(
            h.0,
            (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            m.cb,
        )
    };
    Some((
        ft(k) + ft(u),
        m.PrivateUsage as u64,
        m.WorkingSetSize as u64,
        ft(c),
    ))
}

/// A process's private memory in MB (0 when unreadable).
pub fn private_mb(pid: u32) -> f64 {
    sample(pid).map(|s| mb(s.1)).unwrap_or(0.0)
}

fn mb(b: u64) -> f64 {
    (b as f64 / 1_048_576.0 * 10.0).round() / 10.0
}

pub struct Row {
    pub p: Proc,
    pub cpu: f64,
    pub private: u64,
}

/// Every process with CPU % of ONE logical processor over `ms`.
pub fn table(ms: u64) -> Vec<Row> {
    let procs = private::snapshot();
    let first: HashMap<u32, u64> = procs
        .iter()
        .filter_map(|p| sample(p.pid).map(|s| (p.pid, s.0)))
        .collect();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(ms.clamp(50, 3000)));
    let dt = t0.elapsed().as_secs_f64() * 10_000_000.0;
    procs
        .into_iter()
        .map(|p| {
            let s = sample(p.pid);
            let cpu = match (s, first.get(&p.pid)) {
                (Some(s), Some(a)) if s.0 >= *a => (s.0 - a) as f64 / dt * 100.0,
                _ => 0.0,
            };
            let private = s.map(|s| s.1).unwrap_or(0);
            Row {
                p,
                cpu: (cpu * 10.0).round() / 10.0,
                private,
            }
        })
        .collect()
}

pub fn list(a: &Value) -> Value {
    let filter = crate::util::arg_str(a, "filter").map(str::to_lowercase);
    let sort = crate::util::arg_str(a, "sort").unwrap_or("cpu");
    let limit = crate::util::arg_i64(a, "limit").unwrap_or(30).clamp(1, 500) as usize;
    let ms = crate::util::arg_i64(a, "sample_ms")
        .unwrap_or(400)
        .clamp(50, 3000) as u64;
    let private = private::scan();
    let mut rows = table(ms);
    let total = rows.len();
    if let Some(f) = &filter {
        rows.retain(|r| r.p.name.to_lowercase().contains(f.as_str()) || r.p.pid.to_string() == *f);
    }
    match sort {
        "memory" | "mem" => rows.sort_by_key(|r| std::cmp::Reverse(r.private)),
        "name" => rows.sort_by_key(|a| a.p.name.to_lowercase()),
        "pid" => rows.sort_by_key(|r| r.p.pid),
        _ => rows.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.private.cmp(&a.private))
        }),
    }
    let matched = rows.len();
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let list: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|r| {
            let mut o = json!({"pid": r.p.pid, "name": r.p.name, "cpu": r.cpu, "private_mb": mb(r.private), "threads": r.p.threads, "parent": r.p.ppid});
            if private.has(r.p.pid) {
                o[crate::ext::brand().private_field] = json!(private.label(r.p.pid));
            }
            o
        })
        .collect();
    json!({
        "processes": total, "matched": matched, "shown": list.len(),
        "cpu_note": format!("cpu = % of one logical processor over {ms} ms; this PC has {cores}"),
        "list": list,
    })
}

pub fn detail(pid: u32, wins: &[crate::win::Win]) -> Result<Value, String> {
    let procs = private::snapshot();
    let me = procs
        .iter()
        .find(|p| p.pid == pid)
        .ok_or_else(|| format!("no process {pid}"))?;
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut parents = Vec::new();
    let mut cur = me.ppid;
    let mut guard = 0;
    while let Some(p) = by_pid.get(&cur) {
        parents.push(json!({"pid": p.pid, "name": p.name}));
        if p.ppid == p.pid || guard > 20 {
            break;
        }
        cur = p.ppid;
        guard += 1;
    }
    let children: Vec<Value> = procs
        .iter()
        .filter(|p| p.ppid == pid && p.pid != pid)
        .map(|p| json!({"pid": p.pid, "name": p.name}))
        .collect();
    let s = sample(pid);
    let private = private::scan();
    let windows: Vec<Value> = wins
        .iter()
        .filter(|w| w.pid == pid)
        .map(crate::win::Win::json)
        .collect();
    let mut o = json!({
        "pid": pid, "name": me.name, "path": private::image_path(pid),
        "threads": me.threads, "private_mb": s.map(|s| mb(s.1)), "working_set_mb": s.map(|s| mb(s.2)),
        "cpu_seconds": s.map(|s| (s.0 as f64 / 1e7 * 10.0).round() / 10.0),
        "parents": parents, "children": children, "windows": windows,
    });
    if private.has(pid) {
        o[crate::ext::brand().private_field] = json!(private.label(pid));
    } else if let Some(c) = private::command_line(pid) {
        o["command_line"] = json!(clip(&redact_cmdline(&c), 2000));
    }
    Ok(o)
}

fn cpu_total(ms: u64) -> f64 {
    let read = || {
        let (mut i, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: out-pointers to locals.
        let _ = unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) };
        (ft(i), ft(k) + ft(u))
    };
    let (i0, t0) = read();
    std::thread::sleep(Duration::from_millis(ms));
    let (i1, t1) = read();
    let total = t1.saturating_sub(t0) as f64;
    if total <= 0.0 {
        return 0.0;
    }
    ((1.0 - i1.saturating_sub(i0) as f64 / total) * 1000.0).round() / 10.0
}

pub fn system() -> Value {
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{
        GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows::core::PCWSTR;

    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized struct we own.
    let _ = unsafe { GlobalMemoryStatusEx(&mut mem) };
    let mut drives = Vec::new();
    let mut buf = [0u16; 512];
    // SAFETY: a buffer we own; then per-drive queries on the root paths it lists.
    unsafe {
        let n = GetLogicalDriveStringsW(Some(&mut buf)) as usize;
        for root in buf[..n.min(buf.len())]
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
        {
            let mut z: Vec<u16> = root.to_vec();
            z.push(0);
            let kind = GetDriveTypeW(PCWSTR(z.as_ptr()));
            if kind != 3 && kind != 2 {
                continue; // fixed and removable only: no network or optical waits
            }
            let (mut free, mut total) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(PCWSTR(z.as_ptr()), None, Some(&mut total), Some(&mut free))
                .is_err()
            {
                continue;
            }
            let mut label = [0u16; 64];
            let _ =
                GetVolumeInformationW(PCWSTR(z.as_ptr()), Some(&mut label), None, None, None, None);
            let ln = label.iter().position(|&c| c == 0).unwrap_or(0);
            drives.push(json!({
                "drive": String::from_utf16_lossy(root), "label": String::from_utf16_lossy(&label[..ln]),
                "free_gb": (free as f64 / 1e9 * 10.0).round() / 10.0, "total_gb": (total as f64 / 1e9 * 10.0).round() / 10.0,
                "removable": kind == 2,
            }));
        }
    }
    let mut ps = SYSTEM_POWER_STATUS::default();
    // SAFETY: a struct we own.
    let battery = if unsafe { GetSystemPowerStatus(&mut ps) }.is_ok()
        && ps.BatteryFlag != 128
        && ps.BatteryLifePercent != 255
    {
        json!({"percent": ps.BatteryLifePercent, "plugged_in": ps.ACLineStatus == 1, "saver": ps.SystemStatusFlag == 1})
    } else {
        Value::Null
    };
    // SAFETY: pure.
    let up = unsafe { GetTickCount64() } / 1000;
    json!({
        "computer": std::env::var("COMPUTERNAME").unwrap_or_default(),
        "user": std::env::var("USERNAME").unwrap_or_default(),
        "windows": os_version(),
        "uptime": format!("{}d {}h {}m", up / 86400, up / 3600 % 24, up / 60 % 60),
        "cpu_percent": cpu_total(300),
        "logical_processors": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "memory_gb": {"used": ((mem.ullTotalPhys - mem.ullAvailPhys) as f64 / 1e9 * 10.0).round() / 10.0, "total": (mem.ullTotalPhys as f64 / 1e9 * 10.0).round() / 10.0, "load_percent": mem.dwMemoryLoad},
        "drives": drives,
        "battery": battery,
        "session": crate::win::session_state(),
        "idle_seconds": crate::win::idle_ms() / 1000,
        "attention": crate::win::attention(),
    })
}

fn os_version() -> String {
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut v = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized struct we own (RtlGetVersion doesn't lie about the version as GetVersionEx does).
    let _ = unsafe { RtlGetVersion(&mut v) };
    let name = if v.dwBuildNumber >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    format!(
        "{name} {}.{}.{}",
        v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_shows_in_the_table_with_memory() {
        let rows = table(50);
        let me = rows.iter().find(|r| r.p.pid == std::process::id()).unwrap();
        assert!(me.private > 0);
    }

    #[test]
    fn system_reads_memory_and_uptime() {
        let s = system();
        assert!(s["memory_gb"]["total"].as_f64().unwrap() > 0.5);
        assert!(s["windows"].as_str().unwrap().starts_with("Windows"));
    }
}
