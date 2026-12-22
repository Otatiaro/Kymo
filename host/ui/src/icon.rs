//! Kymo's icon on the window: its thick bars at 32 px and below, the
//! timeline with its rails and cursor above (`host/assets/icons.ps1`).
//!
//! On Windows, the executable's icon (`kymo-ui.rc`), each place the system
//! shows it taking the image of the size it asks for; elsewhere, the image of
//! 256 px, which the desktop scales. A Linux desktop that takes its icons
//! from the installed ones (Wayland's) finds them by the window's app id,
//! `kymo-ui`, the name of the menu entry `--register` installs
//! (`host/assets/kymo-ui.desktop`).

use eframe::egui::{IconData, ViewportBuilder};

/// The app id of the window, the `.desktop` file's name.
const APP_ID: &str = "kymo-ui";

/// `viewport` with Kymo's icon and app id, eframe's own icon left out.
pub(crate) fn viewport(viewport: ViewportBuilder) -> ViewportBuilder {
    let viewport = viewport.with_app_id(APP_ID);
    // On Windows, an empty icon: `set` gives the window the executable's.
    #[cfg(windows)]
    let icon = IconData::default();
    #[cfg(not(windows))]
    let icon = png();
    viewport.with_icon(icon)
}

/// The icon of 256 px, decoded.
#[cfg(any(not(windows), test))]
fn png() -> IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icons/256.png")).expect("the icon is a PNG")
}

/// Gives the window the executable's icon, small and big, at the sizes the
/// system asks.
#[cfg(windows)]
pub(crate) fn set(window: &impl raw_window_handle::HasWindowHandle) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON, SM_CXSMICON,
        SendMessageW, WM_SETICON,
    };

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: the handle is the live window eframe made; the icon, the
        // resource 1 of this executable, stays the window's for its life.
        unsafe {
            let side = GetSystemMetrics(metric);
            let icon = LoadImageW(
                GetModuleHandleW(std::ptr::null()),
                1 as _,
                IMAGE_ICON,
                side,
                side,
                LR_DEFAULTCOLOR,
            );
            if !icon.is_null() {
                SendMessageW(handle.hwnd.get() as _, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The icon the window takes off Windows is square, of 256 px.
    #[test]
    fn the_icon_is_of_256_px() {
        let icon = png();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
