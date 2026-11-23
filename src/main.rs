#![windows_subsystem = "windows"]
use std::{env, ffi::OsString, io, path::Path, process::Command, ptr};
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
fn browser_arguments(args: impl IntoIterator<Item = OsString>) -> io::Result<Vec<OsString>> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(vec![]);
    };
    let mut result = Vec::new();
    let dest = match first.to_str() {
        Some("--addons") => {
            result.push("about:addons".into());
            None
        }
        Some("--settings" | "--preferences") => {
            result.push("about:preferences".into());
            None
        }
        Some("--private-window") => {
            result.push("--private-window".into());
            args.next()
        }
        Some("--new-tab" | "--new-window") => args.next(),
        _ => Some(first),
    };
    if args.next().is_some() {
        return Err(io::Error::other("Supply one destination per launch."));
    }
    if let Some(d) = dest {
        let s = d.to_string_lossy();
        if !(s.to_ascii_lowercase().starts_with("https://")
            || matches!(s.as_ref(), "about:addons" | "about:preferences"))
            || s.chars().any(char::is_control)
        {
            return Err(io::Error::other(
                "Cove Native accepts HTTPS addresses, about:addons, and about:preferences.",
            ));
        }
        result.push(d);
    }
    Ok(result)
}
unsafe fn browser_window(runtime: &Path) -> HWND {
    let class = wide("NativeWindowsGuiWindow");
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
    let args = browser_arguments(env::args_os().skip(1))?;
    let native = env::current_exe()?.with_file_name("Cove Native.exe");
    if !native.is_file() {
        return Err(io::Error::other(
            "Place Cove Native.exe beside this launcher.",
        ));
    }
    if args.is_empty() {
        let w = unsafe { browser_window(&native) };
        if w != 0 {
            unsafe {
                if IsIconic(w) != 0 {
                    ShowWindow(w, SW_RESTORE);
                }
                SetForegroundWindow(w);
            }
            return Ok(());
        }
    }
    Command::new(&native)
        .current_dir(native.parent().unwrap())
        .args(args)
        .spawn()?;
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
    fn launches_native_destinations() {
        for (input, expected) in [
            ("--addons", "about:addons"),
            ("--settings", "about:preferences"),
            ("--private-window", "--private-window"),
        ] {
            assert_eq!(
                browser_arguments([input.into()]).unwrap(),
                vec![OsString::from(expected)]
            );
        }
        assert_eq!(
            browser_arguments(["--new-tab".into(), "https://example.com/".into()]).unwrap(),
            vec![OsString::from("https://example.com/")]
        );
        assert!(browser_arguments(["--private-window".into(), "--marionette".into()]).is_err());
        assert!(browser_arguments(["--addons".into(), "https://example.com".into()]).is_err());
    }
}
