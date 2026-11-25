use crate::{proxy_switch::SavedWindow, BrowserWindow};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, MSG, WM_TIMER};

pub(super) struct Journal {
    folder: PathBuf,
    _lock: File,
    last: Vec<u8>,
}

thread_local! {
    static TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn enable() {
    ENABLED.set(true);
}

impl Journal {
    pub fn open(directory: &Path) -> io::Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("silentfox-recovery.lock"))?;
        lock.try_lock()?;
        Ok(Self {
            folder: directory.to_owned(),
            _lock: lock,
            last: Vec::new(),
        })
    }

    pub fn previous(&self) -> io::Result<Vec<SavedWindow>> {
        let path = self.folder.join("silentfox-session.json");
        match File::open(path) {
            Ok(file) if file.metadata()?.len() <= 4 * 1024 * 1024 => {
                let windows: Vec<SavedWindow> = serde_json::from_reader(file)?;
                if windows.len() > 64 || windows.iter().any(|window| !window.valid()) {
                    return Err(io::Error::other("Invalid saved session."));
                }
                Ok(windows)
            }
            Ok(_) => Err(io::Error::other("Saved session is too large.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub fn checkpoint(&mut self, windows: &[BrowserWindow]) -> io::Result<()> {
        if windows.is_empty() {
            return Ok(());
        }
        let snapshot: Vec<_> = windows
            .iter()
            .map(|window| SavedWindow::capture(&window.app))
            .collect();
        let bytes = serde_json::to_vec(&snapshot)?;
        if bytes == self.last {
            return Ok(());
        }
        let mut temp = tempfile::NamedTempFile::new_in(&self.folder)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(self.folder.join("silentfox-session.json"))
            .map_err(|error| error.error)?;
        self.last = bytes;
        Ok(())
    }
}

pub(super) fn changed() {
    if !ENABLED.get() {
        return;
    }
    TIMER.with(|timer| {
        if timer.get() == 0 {
            timer.set(unsafe { SetTimer(0, 0, 550, None) });
        }
    });
}

pub(super) fn consume(message: &MSG) -> bool {
    TIMER.with(|timer| {
        let id = timer.get();
        if id == 0 || message.message != WM_TIMER || message.hwnd != 0 || message.wParam != id {
            return false;
        }
        unsafe {
            KillTimer(0, id);
        }
        timer.set(0);
        true
    })
}
