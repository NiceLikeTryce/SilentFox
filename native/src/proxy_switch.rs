use super::*;
use serde::{Deserialize, Serialize};
use silentfox::proxy;
use std::{fs, io, os::windows::process::CommandExt, path::PathBuf, process::Command, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::Threading::*,
};

const RESUME: &str = "--resume-silentfox-proxy";
pub(super) const VPN_WINDOW: &str = "--vpn-window";
const VPN_INSTALLED: u32 = WM_APP + 0x75;

thread_local! {
    static AVAILABLE: Cell<bool> = const { Cell::new(true) };
    static INSTALLING: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn available() -> bool {
    AVAILABLE.get()
}

pub(super) fn install_vpn() -> io::Result<()> {
    if INSTALLING.get() || available() || private_window() {
        return Ok(());
    }
    let folder = directory()?;
    let mut installer = Command::new(folder.join("SilentFoxVPNSetup.exe"))
        .current_dir(folder)
        .spawn()?;
    INSTALLING.set(true);
    let thread = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        let success = installer.wait().is_ok_and(|status| status.success());
        unsafe { PostThreadMessageW(thread, VPN_INSTALLED, usize::from(success), 0); }
    });
    Ok(())
}

pub(super) fn installed(msg: &MSG) -> Option<io::Result<bool>> {
    if msg.hwnd != 0 || msg.message != VPN_INSTALLED {
        return None;
    }
    INSTALLING.set(false);
    Some(if msg.wParam != 0 {
        directory().and_then(|folder| {
            let config = proxy::Config::load(&folder)?;
            if !config.toolbar_available() || config.address().is_none() {
                return Err(io::Error::other("VPN setup did not provide a proxy address."));
            }
            AVAILABLE.set(true);
            Ok(true)
        })
    } else {
        Ok(false)
    })
}

#[derive(Deserialize)]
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
    #[serde(default)]
    pinned: Vec<bool>,
}

fn directory() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.parent().unwrap().to_owned())
}

static PRIVATE_PROFILE: OnceLock<PathBuf> = OnceLock::new();

fn sweep_stale_private_profiles(keep: Option<&std::path::Path>) {
    let temp = std::env::temp_dir();
    let Ok(entries) = fs::read_dir(&temp) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.is_some_and(|k| k == path.as_path()) {
            continue;
        }
        let is_private = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("silentfox-private-"));
        if is_private && path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn private_profile_dir() -> io::Result<PathBuf> {
    if let Some(existing) = PRIVATE_PROFILE.get() {
        return Ok(existing.clone());
    }
    sweep_stale_private_profiles(None);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "silentfox-private-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir)?;
    let _ = PRIVATE_PROFILE.set(dir.clone());
    Ok(PRIVATE_PROFILE.get().cloned().unwrap_or(dir))
}

pub(super) fn cleanup_private_profile() {
    if let Some(dir) = PRIVATE_PROFILE.get() {
        for _ in 0..10 {
            if !dir.exists() || fs::remove_dir_all(dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    sweep_stale_private_profiles(None);
}

pub(super) fn web_profile() -> io::Result<PathBuf> {
    if private_window() {
        return private_profile_dir();
    }
    Ok(directory()?.join(if proxy::enabled() {
        "silentfox-vpn-web-profile"
    } else {
        "silentfox-web-profile"
    }))
}

pub(super) fn configure(app: &Browser) -> io::Result<()> {
    if !available() {
        return Ok(());
    }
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
    if !available() {
        return Ok(());
    }
    if private_window() {
        return Err(io::Error::other(
            "Change the proxy from a regular SilentFox window.",
        ));
    }
    if proxy::enabled() {
        unsafe {
            PostMessageW(app.window.handle.hwnd().unwrap() as _, WM_CLOSE, 0, 0);
        }
        return Ok(());
    }
    let folder = directory()?;
    let mut config = proxy::Config::load(&folder)?;
    if config.address().is_none() {
        let Some(address) = warp_proxy()? else {
            return configure(app);
        };
        config.set_address(address);
        config.save(&folder)?;
    }
    config.enabled = true;
    config.check_enable()?;
    Command::new(std::env::current_exe()?).arg(VPN_WINDOW).spawn()?;
    Ok(())
}

fn warp_proxy() -> io::Result<Option<String>> {
    let Some(cli) = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join(r"Cloudflare\Cloudflare WARP\warp-cli.exe"))
        .filter(|path| path.is_file())
    else {
        return Ok(None);
    };
    let read = |command| -> io::Result<serde_json::Value> {
        let output = Command::new(&cli)
            .args(["-j", command])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("Could not read Cloudflare WARP status."));
        }
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let config = read("settings")?;
    let settings = &config["settings"];
    if settings["operation_mode"] != "proxy" {
        return Err(io::Error::other(
            "Select Local proxy mode in Cloudflare WARP first, or set a custom endpoint in Configure browser proxy.",
        ));
    }
    if read("status")?["status"] != "Connected" {
        return Err(io::Error::other("Connect Cloudflare WARP in Local proxy mode first."));
    }
    let port = settings["proxy_port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|&port| port != 0)
        .ok_or_else(|| io::Error::other("Cloudflare WARP has no local proxy port."))?;
    Ok(Some(format!("http://127.0.0.1:{port}")))
}

pub(super) fn startup() -> io::Result<Option<Session>> {
    let folder = directory()?;
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().map(std::ffi::OsString::as_os_str) != Some(std::ffi::OsStr::new(RESUME)) {
        let mut config = proxy::Config::load(&folder)?;
        config.enabled = args.any(|arg| arg == VPN_WINDOW);
        proxy::initialize(&config)?;
        AVAILABLE.set(config.toolbar_available());
        return Ok(None);
    }
    // An older running copy can hand its tabs to this executable during an update.
    args.next();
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
    config.enabled = session.proxy_enabled && config.toolbar_available();
    proxy::initialize(&config)?;
    AVAILABLE.set(config.toolbar_available());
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
        let pinned = app.tabs.borrow().iter().map(|tab| tab.pinned).collect();
        Self { placement, tabs, active: app.active.get(), pinned }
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
        let pinned_flags = self.pinned;
        let has_pinned = pinned_flags.iter().any(|&p| p);
        for (index, url) in self.tabs.into_iter().enumerate() {
            if index != 0 && app.append_tab(Screen::Home).is_err() {
                break;
            }
            let mut tabs = app.tabs.borrow_mut();
            let tab = &mut tabs[index];
            tab.pinned = pinned_flags.get(index).copied().unwrap_or(false);
            tab.state.title = browser_name().into();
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
            tab.state.title = format!("{label} — {}", browser_name());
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
        if has_pinned {
            app.refresh_tab_strip();
        }
    }
}
