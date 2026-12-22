//! Target access through SEGGER's J-Link library (`JLink_x64.dll`,
//! `libjlinkarm.so`), which drives a J-Link over its own USB driver.
//!
//! The library keeps one connection per process, so a single J-Link target
//! can be open at a time.

use super::{Connection, Result, Target};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

#[cfg(windows)]
const DEFAULT_PATHS: &[&str] = &[r"C:\Program Files\SEGGER\JLink\JLink_x64.dll"];
#[cfg(not(windows))]
const DEFAULT_PATHS: &[&str] = &["/opt/SEGGER/JLink/libjlinkarm.so", "libjlinkarm.so"];

/// Overrides the library path.
const PATH_VARIABLE: &str = "KYMO_JLINK_LIBRARY";

const INTERFACE_SWD: c_int = 1;

/// JLINKARM_SWO_Control's commands, from JLinkARMDLL.h.
const SWO_CMD_START: u32 = 0;
const SWO_CMD_FLUSH: u32 = 2;
const SWO_CMD_GET_SPEED_INFO: u32 = 3;
const SWO_CMD_GET_NUM_BYTES: u32 = 10;
const SWO_CMD_SET_BUFFERSIZE_HOST: u32 = 20;
const SWO_CMD_SET_BUFFERSIZE_EMU: u32 = 21;
/// SWO as UART: NRZ, the encoding kymo::dwt::start<TraceClock, Baud>() sets.
const SWO_INTERFACE_UART: u32 = 0;
/// The library's buffer of SWO bytes between two reads: 16 MiB holds more
/// than a second of a 100 MBd line.
const SWO_HOST_BUFFER: u32 = 16 << 20;
/// The probe's own buffer, asked as large as it gives.
const SWO_PROBE_BUFFER: u32 = 64 << 20;

/// JLINKARM_SWO_START_INFO.
#[repr(C)]
struct SwoStart {
    size_of_struct: u32,
    interface: u32,
    speed: u32,
}

/// JLINKARM_SWO_SPEED_INFO: the probe's rates, `base_freq` divided by a
/// whole number from `min_div` to `max_div`.
#[repr(C)]
#[derive(Default)]
struct SwoSpeedInfo {
    size_of_struct: u32,
    interface: u32,
    base_freq: u32,
    min_div: u32,
    max_div: u32,
    min_prescale: u32,
    max_prescale: u32,
}

/// Whether the probe receives `baud` within the 3 % SEGGER allows: the rate
/// it is closest to, `base / n`, `n` from `min_div` to `max_div`.
fn receives(info: &SwoSpeedInfo, baud: u32) -> bool {
    if baud == 0 || info.base_freq == 0 {
        return false;
    }
    let n = ((u64::from(info.base_freq) + u64::from(baud) / 2) / u64::from(baud)).clamp(
        u64::from(info.min_div.max(1)),
        u64::from(info.max_div.max(info.min_div).max(1)),
    );
    let rate = u64::from(info.base_freq) / n;
    rate.abs_diff(u64::from(baud)) * 100 <= 3 * u64::from(baud)
}

type LogCallback = unsafe extern "C" fn(*const c_char);

/// The entry points used, with the signatures of SEGGER's JLinkARMDLL.h.
struct Api {
    select_by_serial: unsafe extern "C" fn(u32) -> c_int,
    open: unsafe extern "C" fn(Option<LogCallback>, Option<LogCallback>) -> *const c_char,
    execute: unsafe extern "C" fn(*const c_char, *mut c_char, c_int) -> c_int,
    select_interface: unsafe extern "C" fn(c_int) -> c_int,
    set_speed: unsafe extern "C" fn(u32),
    /// -> the debug clock in kHz
    get_speed: unsafe extern "C" fn() -> u16,
    connect: unsafe extern "C" fn() -> c_int,
    /// (address, count, words, status per word) -> words read, negative on error
    read_u32: unsafe extern "C" fn(u32, u32, *mut u32, *mut u8) -> c_int,
    close: unsafe extern "C" fn(),
    /// (command, data) -> 0 or more on success, negative on error
    swo_control: unsafe extern "C" fn(u32, *mut c_void) -> c_int,
    /// (bytes, offset, count in and out)
    swo_read: unsafe extern "C" fn(*mut u8, u32, *mut u32),
    /// (address, word) -> 0 on success
    write_u32: unsafe extern "C" fn(u32, u32) -> c_int,
}

impl Api {
    /// # Safety
    /// The library must be SEGGER's J-Link library.
    unsafe fn resolve(library: &Library) -> Result<Self> {
        // SAFETY: the caller guarantees the library, hence the signatures.
        unsafe {
            Ok(Self {
                select_by_serial: *library.get(b"JLINKARM_EMU_SelectByUSBSN")?,
                open: *library.get(b"JLINKARM_OpenEx")?,
                execute: *library.get(b"JLINKARM_ExecCommand")?,
                select_interface: *library.get(b"JLINKARM_TIF_Select")?,
                set_speed: *library.get(b"JLINKARM_SetSpeed")?,
                get_speed: *library.get(b"JLINKARM_GetSpeed")?,
                connect: *library.get(b"JLINKARM_Connect")?,
                read_u32: *library.get(b"JLINKARM_ReadMemU32")?,
                close: *library.get(b"JLINKARM_Close")?,
                swo_control: *library.get(b"JLINKARM_SWO_Control")?,
                swo_read: *library.get(b"JLINKARM_SWO_Read")?,
                write_u32: *library.get(b"JLINKARM_WriteU32")?,
            })
        }
    }
}

unsafe extern "C" fn report_error(message: *const c_char) {
    if !message.is_null() {
        // SAFETY: the library passes a NUL-terminated string.
        let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
        eprintln!("J-Link: {text}");
    }
}

pub(crate) struct JLinkTarget {
    api: Api,
    /// Keeps the entry points of `api` loaded; dropped last.
    _library: Library,
    status: Vec<u8>,
    /// Whether the library opened the probe, which drop then closes.
    opened: bool,
}

impl JLinkTarget {
    pub(crate) fn open(connection: &Connection) -> Result<Self> {
        let chip = connection.chip.as_deref().ok_or("J-Link needs --chip")?;
        let library = load_library()?;
        // SAFETY: load_library only loads the J-Link library.
        let api = unsafe { Api::resolve(&library)? };
        let mut target = Self {
            api,
            _library: library,
            status: Vec::new(),
            opened: false,
        };
        // SAFETY: the calls follow the order the library documents: select
        // the probe, open, configure, connect.
        unsafe {
            if let Some(serial) = &connection.probe {
                let serial: u32 = serial.parse()?;
                if (target.api.select_by_serial)(serial) < 0 {
                    return Err(format!("no J-Link with serial number {serial}").into());
                }
            }
            let failure = (target.api.open)(None, Some(report_error));
            if !failure.is_null() {
                let text = CStr::from_ptr(failure).to_string_lossy();
                return Err(format!("J-Link open failed: {text}").into());
            }
            target.opened = true;
            // No dialog box: a bench runs unattended.
            target.command("SetBatchMode = 1")?;
            target.command("SuppressInfoUpdateFW")?;
            // The target's debug setup is its own: by default the library
            // clears DEMCR and DWT_CTRL on close, the trace the program
            // started on SWO with them.
            target.command("SetSkipDebugDeInit = 1")?;
            target.command(&format!("Device = {chip}"))?;
            (target.api.select_interface)(INTERFACE_SWD);
            (target.api.set_speed)(connection.speed_khz);
            if (target.api.connect)() < 0 {
                return Err("J-Link could not connect to the target".into());
            }
        }
        Ok(target)
    }

    fn command(&self, command: &str) -> Result<()> {
        let text = CString::new(command)?;
        let mut error = [0 as c_char; 256];
        // SAFETY: both buffers are valid for the call; the size is the buffer's.
        unsafe { (self.api.execute)(text.as_ptr(), error.as_mut_ptr(), error.len() as c_int) };
        if error[0] != 0 {
            // SAFETY: the library NUL-terminates what it writes in the buffer.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            return Err(format!("J-Link command {command:?}: {message}").into());
        }
        Ok(())
    }
}

fn load_library() -> Result<Library> {
    let candidates: Vec<String> = match std::env::var(PATH_VARIABLE) {
        Ok(path) => vec![path],
        Err(_) => DEFAULT_PATHS.iter().map(|path| path.to_string()).collect(),
    };
    let mut errors = Vec::new();
    for path in &candidates {
        // SAFETY: loading the vendor library runs its initialisation code,
        // as the vendor tools do.
        match unsafe { Library::new(path) } {
            Ok(library) => return Ok(library),
            Err(error) => errors.push(format!("{path}: {error}")),
        }
    }
    Err(format!("J-Link library not found ({}); set {PATH_VARIABLE}", errors.join("; ")).into())
}

impl Target for JLinkTarget {
    fn speed_khz(&self) -> Option<u32> {
        // SAFETY: the library is open, as long as self is.
        Some(u32::from(unsafe { (self.api.get_speed)() }))
    }

    fn read_words(&mut self, address: u32, words: &mut [u32]) -> Result<()> {
        self.status.resize(words.len(), 0);
        // SAFETY: both buffers hold words.len() items.
        let read = unsafe {
            (self.api.read_u32)(
                address,
                words.len() as u32,
                words.as_mut_ptr(),
                self.status.as_mut_ptr(),
            )
        };
        if read != words.len() as c_int {
            return Err(format!("J-Link read at {address:#010x} returned {read}").into());
        }
        Ok(())
    }

    /// The library writes DWT_CTRL as it connects, keeping its cycle counter
    /// alone: no command string keeps it from it.
    fn connect_rewrites_dwt(&self) -> bool {
        true
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        // SAFETY: the library is open, as long as self is.
        let status = unsafe { (self.api.write_u32)(address, value) };
        if status != 0 {
            return Err(format!("J-Link write at {address:#010x} returned {status}").into());
        }
        Ok(())
    }

    /// The probe's SWO capture alone: JLINKARM_SWO_Control does not write the
    /// target's TPIU, DWT or ITM, unlike JLINKARM_SWO_EnableTarget.
    fn start_swo(&mut self, baud: u32) -> Result<()> {
        let mut info = SwoSpeedInfo {
            size_of_struct: size_of::<SwoSpeedInfo>() as u32,
            interface: SWO_INTERFACE_UART,
            ..SwoSpeedInfo::default()
        };
        // SAFETY: the command fills a JLINKARM_SWO_SPEED_INFO through the pointer.
        let status = unsafe { (self.api.swo_control)(SWO_CMD_GET_SPEED_INFO, (&raw mut info).cast()) };
        if status >= 0 && !receives(&info, baud) {
            return Err(format!(
                "the J-Link receives SWO at {} Hz divided by {} to {}, not at {baud} Bd",
                info.base_freq, info.min_div, info.max_div
            )
            .into());
        }
        for (command, size) in [
            (SWO_CMD_SET_BUFFERSIZE_HOST, SWO_HOST_BUFFER),
            (SWO_CMD_SET_BUFFERSIZE_EMU, SWO_PROBE_BUFFER),
        ] {
            let mut size = size;
            // SAFETY: the command reads a U32 through the pointer.
            unsafe { (self.api.swo_control)(command, (&raw mut size).cast()) };
        }
        let mut start = SwoStart {
            size_of_struct: size_of::<SwoStart>() as u32,
            interface: SWO_INTERFACE_UART,
            speed: baud,
        };
        // SAFETY: the command reads a JLINKARM_SWO_START_INFO through the pointer.
        let status = unsafe { (self.api.swo_control)(SWO_CMD_START, (&raw mut start).cast()) };
        if status < 0 {
            return Err(format!("J-Link could not receive SWO at {baud} Bd ({status})").into());
        }
        Ok(())
    }

    fn read_swo(&mut self) -> Result<Vec<u8>> {
        // SAFETY: the command takes no data.
        let held = unsafe { (self.api.swo_control)(SWO_CMD_GET_NUM_BYTES, std::ptr::null_mut()) };
        if held < 0 {
            return Err(format!("J-Link SWO count failed ({held})").into());
        }
        let mut bytes = vec![0u8; held as usize];
        let mut count = held as u32;
        // SAFETY: the buffer holds `count` bytes; the library writes no more
        // and sets `count` to what it wrote.
        unsafe { (self.api.swo_read)(bytes.as_mut_ptr(), 0, &raw mut count) };
        bytes.truncate(count as usize);
        // SAFETY: the command reads a U32, the bytes to drop from the buffer.
        unsafe { (self.api.swo_control)(SWO_CMD_FLUSH, (&raw mut count).cast()) };
        Ok(bytes)
    }
}

impl Drop for JLinkTarget {
    fn drop(&mut self) {
        if self.opened {
            // SAFETY: ends the connection opened in `open`; the library is still loaded.
            unsafe { (self.api.close)() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SwoSpeedInfo, receives};

    #[test]
    fn a_rate_is_received_within_three_percent_of_a_divisor() {
        // A J-Link Pro V4: 3.2 GHz divided by 64 or more.
        let pro = SwoSpeedInfo {
            base_freq: 3_200_000_000,
            min_div: 64,
            max_div: 0x10000,
            ..SwoSpeedInfo::default()
        };
        assert!(receives(&pro, 50_000_000));
        assert!(receives(&pro, 25_000_000));
        assert!(receives(&pro, 12_500_000));
        assert!(receives(&pro, 8_000_000));
        assert!(!receives(&pro, 100_000_000), "beyond its fastest rate");
        assert!(!receives(&pro, 0));
        // 60 MHz divided by 7 or 8: 8.57 or 7.5 MBd, 8 MBd 6 % off either.
        let slow = SwoSpeedInfo {
            base_freq: 60_000_000,
            min_div: 7,
            max_div: 8,
            ..SwoSpeedInfo::default()
        };
        assert!(!receives(&slow, 8_000_000));
    }
}
