use crate::{destination, extensions::Addons};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use url::Url;
use windows_sys::Win32::System::JobObjects::*;
struct PlaybackJob(OwnedHandle);
impl PlaybackJob {
    fn new() -> Result<Self, String> {
        unsafe {
            let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw == 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            let handle = OwnedHandle::from_raw_handle(raw as _);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                &info as *const _ as _,
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error().to_string());
            }
            Ok(Self(handle))
        }
    }
    fn attach(&self, child: &mut std::process::Child) -> Result<(), String> {
        if unsafe {
            AssignProcessToJobObject(self.0.as_raw_handle() as _, child.as_raw_handle() as _)
        } == 0
        {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err.to_string());
        }
        Ok(())
    }
}

pub fn watch_url(url: &Url) -> Option<Url> {
    if url.scheme() != "https" || url.port().is_some() {
        return None;
    }
    let id = match url.host_str()? {
        "youtube.com" | "www.youtube.com" | "m.youtube.com" if url.path() == "/watch" => {
            url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned()
        }
        "youtu.be" => url.path().strip_prefix('/')?.to_owned(),
        _ => return None,
    };
    if id.len() != 11
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return None;
    }
    Url::parse(&format!("https://www.youtube.com/watch?v={id}")).ok()
}
fn resolve(
    job: &PlaybackJob,
    folder: &Path,
    url: &Url,
    cancel: &AtomicBool,
) -> Result<Vec<Url>, String> {
    let mut child=Command::new(folder.join("yt-dlp.exe")).args(["--ignore-config","--no-plugin-dirs","--no-js-runtimes","--no-cache-dir","--no-playlist","--no-warnings","--socket-timeout","8","--retries","0","-f","bv[ext=mp4][vcodec^=avc1][height<=720][protocol=https]+ba[ext=m4a][protocol=https]/best[ext=mp4][protocol=https]","-g","--",url.as_str()])
        .creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"Install the pinned SilentFox media helpers to play video.")?;
    job.attach(&mut child)?;
    let mut pipe = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        io::copy(&mut std::io::Read::take(&mut pipe, 65537), &mut v).map(|_| v)
    });
    let start = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(35) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Video lookup stopped.".into());
        }
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let bytes = reader
        .join()
        .map_err(|_| "Video lookup failed.")?
        .map_err(|e| e.to_string())?;
    if !status.success() || bytes.len() > 65536 {
        return Err("YouTube did not offer a supported public stream.".into());
    }
    let streams = std::str::from_utf8(&bytes)
        .map_err(|_| "Invalid stream response.")?
        .lines()
        .map(|s| destination(s, None))
        .collect::<Result<Vec<_>, _>>()?;
    if !(1..=2).contains(&streams.len())
        || streams.iter().any(|u| {
            !u.host_str()
                .is_some_and(|h| h.ends_with(".googlevideo.com"))
        })
    {
        return Err("Unexpected media destination.".into());
    }
    Ok(streams)
}
pub fn play(
    url: &Url,
    folder: &Path,
    hwnd: isize,
    addons: &Addons,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if crate::proxy::enabled() {
        return Err("Open this video in a regular tab while the browser proxy is on.".into());
    }
    let url = watch_url(url).ok_or("Unsupported video address.")?;
    if addons.blocked(&url) {
        return Err("Video site blocked by your rules.".into());
    }
    let job = PlaybackJob::new()?;
    let streams = resolve(&job, folder, &url, cancel)?;
    if streams
        .iter()
        .any(|u| addons.host_blocked(u) || addons.network_blocked(u, &url, "media"))
    {
        return Err("Video CDN blocked by your rules.".into());
    }
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut cmd = Command::new(folder.join("mpv.exe"));
    cmd.args([
        "--no-config",
        "--load-scripts=no",
        "--ytdl=no",
        "--no-terminal",
        "--hwdec=auto-safe",
        "--sub-auto=no",
        "--audio-file-auto=no",
        "--network-timeout=12",
    ])
    .arg(format!("--wid={hwnd}"));
    if let Some(audio) = streams.get(1) {
        cmd.arg(format!("--audio-file={audio}"));
    }
    let mut child = cmd
        .arg("--")
        .arg(streams[0].as_str())
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "The native video player could not start.")?;
    job.attach(&mut child)?;
    loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err("Native video playback failed.".into())
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
