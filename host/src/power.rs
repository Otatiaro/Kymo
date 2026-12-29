//! The process out of Windows power throttling. Windows throttles a process
//! without a window in the foreground: it slows its execution, by several
//! times after a few seconds of work, and coarsens its timers. `kymo record`
//! and `kymo mcp` run so, the one draining a probe, the other answering an
//! agent that waits on each call. The drain also runs at a raised priority.

/// Takes the process out of power throttling; nothing to do off Windows.
#[cfg(windows)]
pub fn unthrottle() -> std::io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation,
    };
    // Every mechanism named in the control mask, none in the state mask: off.
    let unthrottled = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    let size = u32::try_from(size_of_val(&unthrottled)).map_err(std::io::Error::other)?;
    // SAFETY: the pseudo handle of the current process is always valid; the
    // state passed is the structure ProcessPowerThrottling takes, with its
    // size.
    let done = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const unthrottled).cast(),
            size,
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn unthrottle() -> std::io::Result<()> {
    Ok(())
}

/// Keeps the drain's pace on Windows, for the calling thread, the drain: the
/// process out of power throttling, which stalls the probe's reads
/// by tens of milliseconds even on an idle machine; the process above the
/// programs of normal priority, and the drain above the process's other
/// threads, so that a loaded machine delays the reads less. The drain waits on
/// the probe most of the time. What fails is warned of: the recording goes on,
/// and may lose events.
#[cfg(windows)]
pub(crate) fn raise_priority() {
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, SetPriorityClass, SetThreadPriority,
        THREAD_PRIORITY_HIGHEST,
    };
    if let Err(error) = unthrottle() {
        eprintln!("warning: could not leave power throttling: {error}");
    }
    // SAFETY: the pseudo handles of the current process and thread are always
    // valid.
    let (class, thread) = unsafe {
        (
            SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS),
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST),
        )
    };
    for (done, what) in [
        (class, "raise the process's priority"),
        (thread, "raise the probe thread's priority"),
    ] {
        if done == 0 {
            eprintln!("warning: could not {what}: {}", std::io::Error::last_os_error());
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn raise_priority() {}
