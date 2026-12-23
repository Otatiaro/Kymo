//! `--register` and `--unregister`: kymo-ui as the application of `.kcap`
//! files for the user running it, from where it is, with no elevation.
//!
//! On Windows, the keys of `HKCU\Software\Classes`: `.kcap` a
//! `Kymo.Capture`, whose icon is the executable's and which it opens. A
//! choice the user made in Windows' own dialog stays theirs. On Linux, in
//! `~/.local/share` (`$XDG_DATA_HOME`): the menu entry, the MIME type
//! `application/x-kymo-capture` of `*.kcap`, and the icons of both; then the
//! desktop's databases updated, the tools that do it run when found.

use kymo::target::Result;

/// The ProgID of a capture.
#[cfg(windows)]
const PROG_ID: &str = "Kymo.Capture";

/// A capture's MIME type, and its icon's name.
#[cfg(any(target_os = "linux", test))]
const MIME: &str = "application/x-kymo-capture";
#[cfg(any(target_os = "linux", test))]
const MIME_ICON: &str = "application-x-kymo-capture";

/// What `--register` does, said once done.
pub(crate) fn register() -> Result<String> {
    let exe = std::env::current_exe()?;
    platform::register(&exe.to_string_lossy())?;
    Ok(format!(
        "kymo-ui ({}) opens .kcap files for this user; kymo-ui --unregister undoes it",
        exe.display()
    ))
}

/// What `--unregister` does, said once done.
pub(crate) fn unregister() -> Result<String> {
    platform::unregister()?;
    Ok("kymo-ui opens .kcap files no more for this user".to_owned())
}

/// The menu entry of kymo-ui at `exe`, of its captures' type: the one the
/// Linux package installs, which runs `kymo-ui` from the path, made to run
/// `exe`.
#[cfg(any(target_os = "linux", test))]
fn desktop(exe: &str) -> String {
    let entry = include_str!("../../assets/kymo-ui.desktop");
    let quoted = format!("\"{}\"", exe.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = String::new();
    for line in entry.lines() {
        match line.strip_prefix("Exec=kymo-ui") {
            Some(rest) => out.push_str(&format!("Exec={quoted}{rest}")),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// The MIME type of a capture, for `mime/packages`: the Linux package's
/// too.
#[cfg(any(target_os = "linux", test))]
fn mime() -> &'static str {
    include_str!("../../assets/kymo.xml")
}

/// The files `--register` writes under the user's data directory, by their
/// path in it: the menu entry, the MIME type, and the icons of the
/// application and of a capture at each size.
#[cfg(any(target_os = "linux", test))]
fn files(exe: &str) -> Vec<(String, Vec<u8>)> {
    const PNGS: [(u32, &[u8]); 7] = [
        (16, include_bytes!("../../assets/icons/16.png")),
        (24, include_bytes!("../../assets/icons/24.png")),
        (32, include_bytes!("../../assets/icons/32.png")),
        (48, include_bytes!("../../assets/icons/48.png")),
        (64, include_bytes!("../../assets/icons/64.png")),
        (128, include_bytes!("../../assets/icons/128.png")),
        (256, include_bytes!("../../assets/icons/256.png")),
    ];
    const SVG: &[u8] = include_bytes!("../../assets/kymo.svg");
    let mut files = vec![
        ("applications/kymo-ui.desktop".to_owned(), desktop(exe).into_bytes()),
        ("mime/packages/kymo.xml".to_owned(), mime().as_bytes().to_vec()),
    ];
    for (size, png) in PNGS {
        for (kind, name) in [("apps", "kymo-ui"), ("mimetypes", MIME_ICON)] {
            files.push((format!("icons/hicolor/{size}x{size}/{kind}/{name}.png"), png.to_vec()));
        }
    }
    for (kind, name) in [("apps", "kymo-ui"), ("mimetypes", MIME_ICON)] {
        files.push((format!("icons/hicolor/scalable/{kind}/{name}.svg"), SVG.to_vec()));
    }
    files
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{MIME, files};
    use kymo::target::Result;
    use std::path::PathBuf;
    use std::process::Command;

    /// `$XDG_DATA_HOME`, else `~/.local/share`.
    fn data() -> Result<PathBuf> {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|data| !data.is_empty()) {
            return Ok(PathBuf::from(data));
        }
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        Ok(PathBuf::from(home).join(".local/share"))
    }

    /// Runs `program` with `arguments` if found; its failure is no error,
    /// the desktop updating its databases itself at the next login.
    fn run(program: &str, arguments: &[&str]) {
        let _ = Command::new(program).args(arguments).status();
    }

    /// The desktop's databases updated after a change under `data`.
    fn update(data: &std::path::Path) {
        let path = |sub: &str| data.join(sub).to_string_lossy().into_owned();
        run("update-mime-database", &[&path("mime")]);
        run("update-desktop-database", &[&path("applications")]);
        run("gtk-update-icon-cache", &["-f", "-t", &path("icons/hicolor")]);
    }

    pub(super) fn register(exe: &str) -> Result<()> {
        let data = data()?;
        for (path, content) in files(exe) {
            let path = data.join(path);
            std::fs::create_dir_all(path.parent().expect("a file in a directory"))?;
            std::fs::write(&path, content)?;
        }
        update(&data);
        run("xdg-mime", &["default", "kymo-ui.desktop", MIME]);
        Ok(())
    }

    pub(super) fn unregister() -> Result<()> {
        let data = data()?;
        for (path, _) in files("") {
            match std::fs::remove_file(data.join(path)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        update(&data);
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::PROG_ID;
    use kymo::target::Result;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
    };
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

    const CLASSES: &str = r"Software\Classes";
    const NOT_FOUND: u32 = 2;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Sets the value `name` (the default one if empty) of the key `path`
    /// under the user's classes to `value`, the key made if missing.
    fn set(path: &str, name: &str, value: &str) -> Result<()> {
        let path = wide(&format!(r"{CLASSES}\{path}"));
        let (name, value) = (wide(name), wide(value));
        let size = u32::try_from(size_of_val(&value[..]))?;
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: the strings end with a NUL and outlive the calls; the key
        // made is closed before returning.
        unsafe {
            let status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            );
            if status != 0 {
                return Err(format!("the registry refuses a key: error {status}").into());
            }
            let status = RegSetValueExW(
                key,
                if name.len() > 1 {
                    name.as_ptr()
                } else {
                    std::ptr::null()
                },
                0,
                REG_SZ,
                value.as_ptr().cast(),
                size,
            );
            RegCloseKey(key);
            if status != 0 {
                return Err(format!("the registry refuses a value: error {status}").into());
            }
        }
        Ok(())
    }

    /// The default value of the key `path` under the user's classes.
    fn get(path: &str) -> Option<String> {
        let path = wide(&format!(r"{CLASSES}\{path}"));
        let mut buffer = [0u16; 256];
        let mut size = u32::try_from(size_of_val(&buffer)).ok()?;
        // SAFETY: the path ends with a NUL; the buffer is as large as said.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
        (status == 0).then(|| String::from_utf16_lossy(&buffer[..length]))
    }

    /// Deletes the key `path` under the user's classes and all below it.
    fn delete(path: &str) -> Result<()> {
        let path = wide(&format!(r"{CLASSES}\{path}"));
        // SAFETY: the path ends with a NUL.
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
        match status {
            0 | NOT_FOUND => Ok(()),
            _ => Err(format!("the registry refuses to delete a key: error {status}").into()),
        }
    }

    /// Tells the shell the associations changed: Explorer draws the icons
    /// again.
    fn notify() {
        // SAFETY: no item is passed with SHCNE_ASSOCCHANGED.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
    }

    pub(super) fn register(exe: &str) -> Result<()> {
        set(PROG_ID, "", "Kymo capture")?;
        set(&format!(r"{PROG_ID}\DefaultIcon"), "", &format!("\"{exe}\",0"))?;
        set(
            &format!(r"{PROG_ID}\shell\open\command"),
            "",
            &format!("\"{exe}\" \"%1\""),
        )?;
        set(".kcap", "", PROG_ID)?;
        set(r".kcap\OpenWithProgids", PROG_ID, "")?;
        notify();
        Ok(())
    }

    pub(super) fn unregister() -> Result<()> {
        delete(PROG_ID)?;
        if get(".kcap").as_deref() == Some(PROG_ID) {
            delete(".kcap")?;
        } else {
            delete(&format!(r".kcap\OpenWithProgids\{PROG_ID}"))?;
        }
        notify();
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use kymo::target::Result;

    pub(super) fn register(_: &str) -> Result<()> {
        Err("--register is for Windows and Linux".into())
    }

    pub(super) fn unregister() -> Result<()> {
        Err("--unregister is for Windows and Linux".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu entry runs the executable where it is, quoted, with the file
    /// opened, and says the type it opens.
    #[test]
    fn the_menu_entry_runs_the_executable_where_it_is() {
        let entry = desktop("/opt/kymo dir/kymo-ui");
        assert!(entry.contains("\nExec=\"/opt/kymo dir/kymo-ui\" %f\n"), "{entry}");
        assert!(entry.contains("\nIcon=kymo-ui\n"));
        assert!(entry.contains(&format!("\nMimeType={MIME};\n")), "{entry}");
        assert_eq!(entry.matches("Exec=").count(), 1);
    }

    /// The MIME type globs the captures and names their icon; each icon is
    /// written for the application and for a capture, at each size.
    #[test]
    fn the_type_and_its_icons_are_written() {
        assert!(mime().contains(&format!(r#"<mime-type type="{MIME}">"#)));
        assert!(mime().contains(&format!(r#"<icon name="{MIME_ICON}"/>"#)));
        assert!(mime().contains(r#"<glob pattern="*.kcap"/>"#));
        let files = files("/k");
        let paths: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert!(paths.contains(&"icons/hicolor/16x16/apps/kymo-ui.png"));
        assert!(paths.contains(&"icons/hicolor/256x256/mimetypes/application-x-kymo-capture.png"));
        assert!(paths.contains(&"icons/hicolor/scalable/apps/kymo-ui.svg"));
        assert_eq!(files.len(), 2 + 7 * 2 + 2);
    }
}
