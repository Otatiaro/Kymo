//! The terminal of kymo-ui on Windows. Built for the Windows subsystem, it
//! opens no console of its own: started from Explorer, a menu or a file
//! association, only its window shows. Started from a terminal, it writes
//! there, attached to the terminal's console; the terminal does not wait for
//! it, unless its output is piped, which it then writes to.

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};

/// Attaches to the console of the process that started kymo-ui, if it has
/// one and one of kymo-ui's outputs goes nowhere: that one then writes
/// there, a redirected one still where it goes.
pub(crate) fn attach() {
    // SAFETY: plain calls on the process's own standard handles; a failure
    // leaves the outputs where they were.
    unsafe {
        let streams = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|stream| (stream, GetStdHandle(stream)));
        let nowhere = |handle: HANDLE| handle.is_null() || handle == INVALID_HANDLE_VALUE;
        if !streams.iter().any(|&(_, handle)| nowhere(handle)) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        // Attached, every output is the console's: a redirected one goes
        // back where it went.
        for (stream, handle) in streams {
            if !nowhere(handle) {
                SetStdHandle(stream, handle);
            }
        }
    }
}
