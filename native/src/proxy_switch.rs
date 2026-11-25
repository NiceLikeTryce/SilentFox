use super::*;
use serde::{Deserialize, Serialize};
use silentfox::proxy;
use std::{fs, io, io::Write, path::PathBuf, process::Command};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::Threading::*,
};

const RESUME: &str = "--resume-silentfox-proxy";

#[derive(Serialize, Deserialize)]
pub(super) struct Session {
    proxy_enabled: bool,
    host: u32,
    web_processes: Vec<u32>,
    pub windows: Vec<SavedWindow>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SavedWindow {
    placement: Option<window_state::WindowState>,
    tabs: Vec<String>,
    active: usize,
}

fn directory() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.parent().unwrap().to_owned())
}

pub(super) fn configure(app: &Browser) -> io::Result<()> {
    let folder = directory()?;
    let mut config = proxy::Config::load(&folder)?;
    if proxy::enabled() {
        return Err(io::Error::other(
            "Turn off the proxy before changing its address.",
        ));
    }
    if let Some(address) = dialogs::text_entry(
        &app.window,
        "Configure Browser Proxy",
        "https://proxy.example:8443",
        config.address().unwrap_or(""),
        "Save",
        proxy::endpoint,
    )
    .map_err(io::Error::other)?
    {
        config.set_address(address);
        config.save(&folder)?;
    }
    Ok(())
}

pub(super) fn request(app: &Browser) -> io::Result<()> {
    if private_window() {
        return Err(io::Error::other(
            "Change the proxy from a regular SilentFox window.",
        ));
    }
    let mut config = proxy::Config::load(&directory()?)?;
    if config.address().is_none() {
        return configure(app);
    }
    config.enabled = !proxy::enabled();
    config.check_enable()?;
    app.proxy_restart.replace(Some(config));
    Ok(())
}

pub(super) fn restart(config: proxy::Config, windows: &[BrowserWindow]) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let host = std::process::id();
    if profile_migration::is_running(&exe, host) {
        return Err(io::Error::other(
            "Close other SilentFox sessions before switching the browser proxy.",
        ));
    }
    let mut web_processes = Vec::new();
    let mut saved = Vec::new();
    for window in windows {
        let app = &window.app;
        let tabs = app.tabs.borrow();
        for web in tabs
            .iter()
            .filter_map(|tab| tab.web.clone())
            .chain(app.warm_web.borrow().clone())
            .chain(app.outgoing_web.borrow().clone())
        {
            if let Some(pid) = web.browser_process() {
                if !web_processes.contains(&pid) {
                    web_processes.push(pid);
                }
            }
        }
        drop(tabs);
        saved.push(SavedWindow::capture(app));
    }
    let session = Session {
        proxy_enabled: config.enabled,
        host,
        web_processes,
        windows: saved,
    };
    let mut file = tempfile::Builder::new()
        .prefix("silentfox-proxy-reopen-")
        .suffix(".json")
        .tempfile_in(exe.parent().unwrap())?;
    serde_json::to_writer(&mut file, &session)?;
    file.flush()?;
    let path = file.into_temp_path().keep().map_err(|error| error.error)?;
    if let Err(error) = Command::new(&exe).args([RESUME]).arg(&path).spawn() {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(())
}

pub(super) fn startup() -> io::Result<Option<Session>> {
    let folder = directory()?;
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(RESUME)) {
        proxy::initialize(&proxy::Config::load(&folder)?)?;
        return Ok(None);
    }
    let path = PathBuf::from(
        args.next()
            .ok_or_else(|| io::Error::other("Missing proxy restart data."))?,
    );
    if path.parent() != Some(folder.as_path())
        || !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.starts_with("silentfox-proxy-reopen-") && name.ends_with(".json")
            })
    {
        return Err(io::Error::other("Invalid proxy restart data path."));
    }
    let file = fs::File::open(&path)?;
    if file.metadata()?.len() > 4 << 20 {
        return Err(io::Error::other("Proxy restart data is too large."));
    }
    let session: Session = serde_json::from_reader(file)?;
    wait_for(session.host)?;
    for &pid in &session.web_processes {
        wait_for(pid)?;
    }
    let mut config = proxy::Config::load(&folder)?;
    config.enabled = session.proxy_enabled;
    proxy::initialize(&config)?;
    config.save(&folder)?;
    fs::remove_file(path)?;
    Ok(Some(session))
}

fn wait_for(pid: u32) -> io::Result<()> {
    if pid == 0 || pid == std::process::id() {
        return Err(io::Error::other("Invalid browser restart process."));
    }
    unsafe {
        let process = OpenProcess(0x0010_0000, 0, pid); // SYNCHRONIZE
        if process == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(87) {
                Ok(())
            } else {
                Err(error)
            };
        }
        let result = WaitForSingleObject(process, 12_000);
        CloseHandle(process);
        if result != WAIT_OBJECT_0 {
            return Err(io::Error::other(
                "SilentFox could not release its web runtime to switch proxies.",
            ));
        }
    }
    Ok(())
}

impl SavedWindow {
    pub fn capture(app: &Browser) -> Self {
        let placement = window_state::WindowState::capture(
            app.window.handle.hwnd().unwrap() as isize,
            app.fullscreen.get().map(|(_, placement)| placement),
        );
        let tabs = app.tabs.borrow().iter().map(|tab| {
            if tab.manager {
                return "about:addons".into();
            }
            if tab.screen == Screen::Settings {
                return "about:preferences".into();
            }
            if tab.screen == Screen::Home {
                return String::new();
            }
            if let Some((_, Destination::Address(url))) = &tab.pending {
                return url.to_string();
            }
            tab.web.as_ref().and_then(|web| url_drop::parse(&web.state().0))
                .or_else(|| url_drop::parse(&tab.state.address))
                .map_or_else(String::new, |url| url.to_string())
        }).collect();
        Self { placement, tabs, active: app.active.get() }
    }

    pub fn valid(&self) -> bool {
        !self.tabs.is_empty() && self.tabs.len() <= 256 && self.active < self.tabs.len()
            && self.tabs.iter().all(|url| {
                url.len() <= 32 * 1024 && (
                    matches!(url.as_str(), "" | "about:preferences" | "about:addons")
                    || url_drop::parse(url).is_some()
                )
            })
    }

    pub fn restore(self, app: &Browser) {
        if !self
            .placement
            .is_some_and(|state| state.show(app.window.handle.hwnd().unwrap() as isize))
        {
            app.window.set_visible(true);
        }
        for (index, url) in self.tabs.into_iter().enumerate() {
            if index != 0 && app.append_tab(Screen::Home).is_err() {
                break;
            }
            let mut tabs = app.tabs.borrow_mut();
            let tab = &mut tabs[index];
            tab.state.title = "SilentFox".into();
            let (screen, manager, label) = match url.as_str() {
                "about:preferences" => (Screen::Settings, false, "Settings"),
                "about:addons" => (Screen::Web, true, "Extensions"),
                _ => {
                    if let Some(url) = url_drop::parse(&url) {
                        tab.screen = Screen::Web;
                        tab.state.page = Page::loading();
                        tab.state.address = url.to_string();
                        tab.button.set_text(url.host_str().unwrap_or("Loading…"));
                        tab.restore_url = Some(url);
                    }
                    continue;
                }
            };
            tab.screen = screen;
            tab.manager = manager;
            tab.state.address = url;
            tab.state.title = format!("{label} — SilentFox");
            tab.button.set_text(label);
        }
        let active = self.active.min(app.tabs.borrow().len() - 1);
        let state = std::mem::take(&mut app.tabs.borrow_mut()[0].state);
        app.restore_tab_state(state);
        if active != 0 {
            app.select_tab(active);
        } else {
            let first = app.tabs.borrow_mut()[0].restore_url.take();
            if let Some(url) = first {
                app.queue_web_at(0, Destination::Address(url));
            }
        }
    }
}
