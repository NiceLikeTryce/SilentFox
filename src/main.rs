#![windows_subsystem = "windows"]

use std::{
    env,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    ptr,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::WindowsAndMessaging::*,
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn file_url(path: &Path) -> String {
    let mut url = String::from("file:///");
    for b in path.to_string_lossy().replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/:-._~".contains(&b) {
            url.push(b as char);
        } else {
            use std::fmt::Write;
            write!(url, "%{b:02X}").unwrap();
        }
    }
    url
}

fn write_asset(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)
}

fn prepare(root: &Path) -> io::Result<PathBuf> {
    let distribution = root.join("runtime/distribution");
    fs::create_dir_all(&distribution)?;
    write_asset(
        &distribution.join("policies.json"),
        include_bytes!("policies.json"),
    )?;
    let profile = root.join("profile");
    fs::create_dir_all(profile.join("chrome"))?;
    let home = root.join("start.html");
    write_asset(&home, include_bytes!("start.html"))?;
    let legacy = format!(
        "{}\nuser_pref(\"browser.startup.homepage\", \"{}\");\n",
        include_str!("privacy.js"),
        file_url(&home)
    );
    let initial = format!(
        "user_pref(\"browser.startup.homepage\", \"{}\");\n\
         user_pref(\"browser.contentblocking.category\", \"strict\");\n\
         user_pref(\"extensions.activeThemeID\", \"firefox-compact-dark@mozilla.org\");\n",
        file_url(&home)
    );
    let profile_prefs = profile.join("prefs.js");
    if !profile_prefs.try_exists()? {
        // Firefox expects a localized resource on the default homepage branch.
        // A local homepage and strict protection mode are ordinary user preferences.
        write_asset(&profile_prefs, initial.as_bytes())?;
    }
    let defaults = root.join("runtime/defaults/pref");
    fs::create_dir_all(&defaults)?;
    let prefs = format!(
        "{}\npref(\"ui.systemUsesDarkTheme\", 1);\npref(\"extensions.activeThemeID\", \"firefox-compact-dark@mozilla.org\");\n",
        include_str!("privacy.js").replace("user_pref(", "pref(")
    );
    write_asset(&defaults.join("cove.js"), prefs.as_bytes())?;
    let user_prefs = profile.join("user.js");
    match fs::read_to_string(&user_prefs) {
        Ok(contents) if contents.lines().eq(legacy.lines()) => {
            let mut backup = profile.join("user.js.cove-legacy");
            if backup.exists() {
                backup = profile.join(format!("user.js.cove-legacy-{}", std::process::id()));
            }
            fs::rename(&user_prefs, backup)?;
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    write_asset(
        &profile.join("chrome/userChrome.css"),
        include_bytes!("chrome.css"),
    )?;
    write_asset(
        &profile.join("chrome/userContent.css"),
        include_bytes!("content.css"),
    )?;
    Ok(profile)
}

unsafe fn browser_window(runtime: &Path) -> HWND {
    let class = wide("MozillaWindowClass");
    let runtime = runtime.to_string_lossy();
    let mut window = 0;
    loop {
        window = FindWindowExW(0, window, class.as_ptr(), ptr::null());
        if window == 0 {
            return 0;
        }
        if IsWindowVisible(window) == 0 || GetWindow(window, GW_OWNER) != 0 {
            continue;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            continue;
        }
        let mut path = [0; 32768];
        let mut len = path.len() as u32;
        let found = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        if found && String::from_utf16_lossy(&path[..len as usize]).eq_ignore_ascii_case(&runtime) {
            return window;
        }
    }
}

fn run() -> io::Result<()> {
    let exe = env::current_exe()?;
    let root = exe
        .parent()
        .ok_or_else(|| io::Error::other("Missing app directory"))?;
    let runtime = root.join("runtime").join("firefox.exe");
    if !runtime.is_file() {
        return Err(io::Error::other(
            "Cove requires its Mozilla runtime in the runtime folder beside the executable.",
        ));
    }

    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("session.lock"))?;
    match lock.try_lock() {
        Ok(()) => (),
        Err(fs::TryLockError::WouldBlock) => {
            for _ in 0..40 {
                let window = unsafe { browser_window(&runtime) };
                if window != 0 {
                    unsafe {
                        if IsIconic(window) != 0 {
                            ShowWindow(window, SW_RESTORE);
                        }
                        SetForegroundWindow(window);
                    }
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            return Err(io::Error::other(
                "Cove is already starting. Check the taskbar.",
            ));
        }
        Err(fs::TryLockError::Error(error)) => return Err(error),
    }

    let profile = prepare(root)?;
    // Firefox owns its top-level window so menu panels and dialogs use native focus.
    Command::new(runtime)
        .args(["-no-remote", "-wait-for-browser", "-profile"])
        .arg(profile)
        .env("MOZ_CRASHREPORTER_DISABLE", "1")
        .spawn()?
        .wait()?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        unsafe {
            MessageBoxW(
                0,
                wide(&e.to_string()).as_ptr(),
                wide("Cove Browser").as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_home_escapes_url_delimiters() {
        assert_eq!(
            file_url(Path::new(r"G:\Cove #1\start.html")),
            "file:///G:/Cove%20%231/start.html"
        );
    }
}
