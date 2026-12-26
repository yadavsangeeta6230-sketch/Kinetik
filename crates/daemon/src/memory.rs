use kinetikwall_shared::ProcessPriority;
use windows::Win32::System::{
    ProcessStatus::K32EmptyWorkingSet,
    Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        SetPriorityClass,
    },
};

/// Gently releases unused resident pages back to Windows so the daemon stays lean
/// in the background (especially helpful on 16 GB systems with integrated GPUs).
pub fn trim_working_set() {
    // SAFETY: Pseudo-handle references the current daemon process safely.
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

pub fn apply_process_priority(priority: ProcessPriority) {
    let class = match priority {
        ProcessPriority::Low => IDLE_PRIORITY_CLASS,
        ProcessPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
    };
    // SAFETY: Updates only the current daemon process's scheduling priority.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), class);
    }
}
