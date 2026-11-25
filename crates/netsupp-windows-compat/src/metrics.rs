//! Cheap system metrics.
//!
//! `GetSystemTimes` deltas give system-wide CPU utilisation without WMI or PDH:
//! no COM initialisation, no background thread, no measurable cost. This matters
//! because the agent must hold under 0.5 % CPU when idle, and querying WMI every
//! few seconds would blow that budget by itself.

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuSample {
    pub cpu_percent: f32,
    pub memory_used_mb: u32,
    pub memory_total_mb: u32,
    pub process_memory_mb: u32,
    pub disk_free_mb: u32,
}

#[derive(Debug, Default)]
pub struct SystemSampler {
    last: Option<(u64, u64, u64)>,
}

impl SystemSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take a sample. The first call after construction reports 0 % CPU (there is
    /// no previous sample to diff against) but still fills the memory fields.
    pub fn sample(&mut self) -> CpuSample {
        let (idle, kernel, user) = system_times();
        let cpu_percent = match self.last {
            Some((prev_idle, prev_kernel, prev_user)) => {
                let idle_delta = idle.saturating_sub(prev_idle);
                let kernel_delta = kernel.saturating_sub(prev_kernel);
                let user_delta = user.saturating_sub(prev_user);
                let total = kernel_delta + user_delta;
                if total == 0 {
                    0.0
                } else {
                    // Kernel time includes idle time on Windows.
                    let busy = total.saturating_sub(idle_delta);
                    ((busy as f64 / total as f64) * 100.0) as f32
                }
            }
            None => 0.0,
        };
        self.last = Some((idle, kernel, user));

        let (used_mb, total_mb) = memory();
        CpuSample {
            cpu_percent: cpu_percent.clamp(0.0, 100.0),
            memory_used_mb: used_mb,
            memory_total_mb: total_mb,
            process_memory_mb: process_memory_mb(),
            disk_free_mb: disk_free_mb(),
        }
    }
}

/// Raw idle/kernel/user 100 ns tick counts.
fn system_times() -> (u64, u64, u64) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::GetSystemTimes;

        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
                return (0, 0, 0);
            }
        }
        (filetime_to_u64(idle), filetime_to_u64(kernel), filetime_to_u64(user))
    }
    #[cfg(not(windows))]
    {
        (0, 0, 0)
    }
}

#[cfg(windows)]
fn filetime_to_u64(time: windows::Win32::Foundation::FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

/// Used and total physical memory in MB.
pub fn memory() -> (u32, u32) {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: core::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe {
            if GlobalMemoryStatusEx(&mut status).is_err() {
                return (0, 0);
            }
        }
        let total_mb = (status.ullTotalPhys / (1024 * 1024)) as u32;
        let used_mb = ((status.ullTotalPhys - status.ullAvailPhys) / (1024 * 1024)) as u32;
        (used_mb, total_mb)
    }
    #[cfg(not(windows))]
    {
        (0, 0)
    }
}

/// Working set of this process, MB.
pub fn process_memory_mb() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::GetCurrentProcess;

        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: core::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                core::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
            .is_err()
            {
                return 0;
            }
        }
        (counters.WorkingSetSize / (1024 * 1024)) as u32
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn disk_free_mb() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        use windows::core::w;

        let mut free = 0u64;
        unsafe {
            if GetDiskFreeSpaceExW(w!("C:\\"), Some(&mut free), None, None).is_err() {
                return 0;
            }
        }
        (free / (1024 * 1024)) as u32
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn uptime_seconds() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::GetTickCount64;
        unsafe { GetTickCount64() / 1000 }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_plausible_memory() {
        let (used, total) = memory();
        if total > 0 {
            assert!(used <= total, "used={used} total={total}");
            assert!(total > 100, "suspiciously small total memory: {total}");
        }
    }

    #[test]
    fn second_sample_produces_cpu_percentage() {
        let mut sampler = SystemSampler::new();
        let first = sampler.sample();
        assert_eq!(first.cpu_percent, 0.0);
        // Burn a little CPU so the delta is non-zero.
        let mut acc = 0u64;
        for i in 0..3_000_000u64 {
            acc = acc.wrapping_add(i % 7);
        }
        assert!(acc > 0);
        let second = sampler.sample();
        assert!(second.cpu_percent >= 0.0 && second.cpu_percent <= 100.0);
        if second.memory_total_mb > 0 {
            assert!(second.process_memory_mb < second.memory_total_mb);
        }
    }

    #[test]
    fn uptime_is_nonzero() {
        assert!(uptime_seconds() > 0);
    }
}
