use crate::{proxy_switch::SavedWindow, BrowserWindow};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, MSG, WM_TIMER};

#[derive(Default)]
struct WriteState {
    latest: Option<Vec<u8>>,
    writing: bool,
    shutdown: bool,
}

pub(super) struct Journal {
    folder: PathBuf,
    _lock: File,
    last: Vec<u8>,
    shared: Arc<(Mutex<WriteState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

thread_local! {
    static TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn enable() {
    ENABLED.set(true);
}

fn persist_bytes(folder: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(folder.join("silentfox-session.json"))
        .map_err(|error| error.error)?;
    Ok(())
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
        let folder = directory.to_owned();
        let shared = Arc::new((Mutex::new(WriteState::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker_folder = folder.clone();
        let worker = std::thread::Builder::new()
            .name("SilentFox session saver".into())
            .spawn(move || {
                let (lock, cvar) = &*worker_shared;
                loop {
                    let bytes = {
                        let Ok(mut state) = lock.lock() else { break };
                        while state.latest.is_none() && !state.shutdown {
                            state = match cvar.wait(state) {
                                Ok(guard) => guard,
                                Err(_) => return,
                            };
                        }
                        if let Some(bytes) = state.latest.take() {
                            state.writing = true;
                            bytes
                        } else {
                            break;
                        }
                    };
                    let _ = persist_bytes(&worker_folder, &bytes);
                    if let Ok(mut state) = lock.lock() {
                        state.writing = false;
                        cvar.notify_all();
                    }
                }
            })
            .ok();
        Ok(Self {
            folder,
            _lock: lock,
            last: Vec::new(),
            shared,
            worker,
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
        self.last = bytes.clone();
        if self.worker.is_some() {
            let (lock, cvar) = &*self.shared;
            if let Ok(mut state) = lock.lock() {
                state.latest = Some(bytes);
                cvar.notify_one();
                return Ok(());
            }
        }
        persist_bytes(&self.folder, &bytes)
    }

    pub fn flush(&mut self) {
        if self.worker.is_none() {
            return;
        }
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            while state.latest.is_some() || state.writing {
                state = match cvar.wait(state) {
                    Ok(guard) => guard,
                    Err(_) => break,
                };
            }
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.shutdown = true;
            cvar.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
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
