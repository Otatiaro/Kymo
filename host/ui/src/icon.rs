//! The window's icons on Windows, from `assets/kymo.ico`: its thick bars at
//! 32 px and below, the timeline with its rails and cursor above. Each place
//! Windows shows the icon takes the image of the size it asks for.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, GetSystemMetrics, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON,
    SendMessageW, WM_SETICON,
};

const ICO: &[u8] = include_bytes!("../assets/kymo.ico");

/// The image of `ico` for a side of `side` pixels: the smallest at least as
/// large, or the largest; an image of 256 pixels has 0 for its side.
fn image(ico: &[u8], side: u32) -> Option<&[u8]> {
    let count = usize::from(u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?));
    let entries = (0..count).filter_map(|n| {
        let entry = ico.get(6 + 16 * n..6 + 16 * (n + 1))?;
        let width = match entry[0] {
            0 => 256,
            width => u32::from(width),
        };
        let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        Some((width, ico.get(offset..offset.checked_add(length)?)?))
    });
    let (fits, larger): (Vec<_>, Vec<_>) = entries.partition(|&(width, _)| width >= side);
    fits.into_iter()
        .min_by_key(|&(width, _)| width)
        .or_else(|| larger.into_iter().max_by_key(|&(width, _)| width))
        .map(|(_, image)| image)
}

/// Gives the window its icons, small and big, at the sizes the system asks.
pub fn set(window: &impl HasWindowHandle) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: the handle is the live window eframe made; the icon,
        // made from bytes of the image that live as long as the process,
        // stays the window's for its life.
        unsafe {
            let side = GetSystemMetrics(metric);
            let Some(image) = image(ICO, side.max(1) as u32) else {
                continue;
            };
            let icon = CreateIconFromResourceEx(
                image.as_ptr(),
                image.len() as u32,
                1,
                0x0003_0000,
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

    /// Each size takes the smallest image at least as large, past the
    /// largest the largest; the images are PNG.
    #[test]
    fn a_size_takes_the_image_that_fits() {
        let side = |side| image(ICO, side).map(|image| (image.len(), &image[1..4]));
        for want in [16, 20, 24, 32, 40, 48, 96, 256, 512] {
            let (_, png) = side(want).expect("an image");
            assert_eq!(png, b"PNG", "{want}");
        }
        assert_ne!(side(16), side(48));
        assert_eq!(side(20), side(24));
        assert_eq!(side(512), side(256));
    }
}
