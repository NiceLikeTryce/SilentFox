use std::{fs, io, path::Path};

const LEGACY_PREFIX: &str = "cove";
const PROFILE_FILES: [&str; 11] = [
    "bookmarks.json",
    "bookmarks.lock",
    "settings.json",
    "settings.lock",
    "extensions",
    "favicons",
    "filters",
    "media",
    "new-tab-images",
    "themes",
    "web-profile",
];

pub(super) fn run() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let folder = exe
        .parent()
        .ok_or_else(|| io::Error::other("Could not locate the SilentFox profile."))?;
    migrate(folder)
}

fn migrate(folder: &Path) -> io::Result<()> {
    let paths = || {
        PROFILE_FILES.into_iter().map(|suffix| {
            (
                folder.join(format!("{LEGACY_PREFIX}-{suffix}")),
                folder.join(format!("silentfox-{suffix}")),
            )
        })
    };
    if !paths().any(|(old, _)| old.exists()) {
        return Ok(());
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join("silentfox-migration.lock"))?;
    lock.lock()?;
    if legacy_running(folder) {
        return Err(io::Error::other("Close the previous browser window before starting SilentFox so your profile can be moved."));
    }
    let mut pending = Vec::new();
    for (old, new) in paths() {
        if old.exists() {
            if new.exists() {
                return Err(io::Error::other(format!(
                    "Both profile paths exist. Keep a backup before resolving the duplicate at {}.",
                    new.display()
                )));
            }
            pending.push((old, new));
        }
    }
    for (index, (old, new)) in pending.iter().enumerate() {
        if let Err(error) = fs::rename(old, new) {
            for (from, to) in pending[..index].iter().rev() {
                if let Err(rollback) = fs::rename(to, from) {
                    return Err(io::Error::other(format!(
                        "Could not move {}: {error}. Rolling back {} also failed: {rollback}.",
                        old.display(),
                        to.display()
                    )));
                }
            }
            return Err(io::Error::other(format!(
                "Could not move {}: {error}",
                old.display()
            )));
        }
    }
    Ok(())
}

fn legacy_running(folder: &Path) -> bool {
    is_running(&folder.join("Cove Native.exe"), 0)
}

pub(super) fn is_running(expected: &Path, ignore_pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle, System::Threading::*, UI::WindowsAndMessaging::*,
    };
    let class = windows_sys::w!("NativeWindowsGuiWindow");
    let mut window = 0;
    unsafe {
        loop {
            window = FindWindowExW(0, window, class, std::ptr::null());
            if window == 0 {
                return false;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == ignore_pid {
                continue;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle == 0 {
                continue;
            }
            let mut name = [0u16; 32768];
            let mut len = name.len() as u32;
            let read = QueryFullProcessImageNameW(handle, 0, name.as_mut_ptr(), &mut len) != 0;
            CloseHandle(handle);
            if read
                && String::from_utf16_lossy(&name[..len as usize])
                    .eq_ignore_ascii_case(&expected.to_string_lossy())
            {
                return true;
            }
        }
    }
}

#[test]
fn migration_moves_existing_profile_and_reopens_without_overwriting_it() {
    let directory = tempfile::tempdir().unwrap();
    let at = directory.path();
    let old = at.join(format!("{LEGACY_PREFIX}-settings.json"));
    let new = at.join("silentfox-settings.json");
    fs::write(&old, b"saved settings").unwrap();
    let old_profile = at.join(format!("{LEGACY_PREFIX}-web-profile"));
    fs::create_dir(&old_profile).unwrap();
    fs::write(old_profile.join("marker"), b"saved profile").unwrap();
    migrate(at).unwrap();
    migrate(at).unwrap();
    assert!(!old.exists());
    assert_eq!(fs::read(&new).unwrap(), b"saved settings");
    assert_eq!(
        fs::read(at.join("silentfox-web-profile/marker")).unwrap(),
        b"saved profile"
    );
    fs::write(&old, b"duplicate").unwrap();
    assert!(migrate(at).is_err());
    assert_eq!(fs::read(new).unwrap(), b"saved settings");
}
