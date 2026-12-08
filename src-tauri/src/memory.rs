#[cfg(windows)]
pub fn current_rss_mb() -> Option<f64> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
        if ok != 0 {
            let mb = (pmc.WorkingSetSize as f64) / (1024.0 * 1024.0);
            Some((mb * 10.0).round() / 10.0)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
pub fn current_rss_mb() -> Option<f64> {
    None
}
