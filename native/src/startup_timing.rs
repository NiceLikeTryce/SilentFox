use std::{
    io::Write,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static TRACE: OnceLock<Option<(Instant, Mutex<std::fs::File>)>> = OnceLock::new();

pub(crate) fn start() {
    let started = Instant::now();
    TRACE.get_or_init(|| {
        let path = std::env::var_os("SILENTFOX_STARTUP_TRACE")?;
        let file = std::fs::File::create(path).ok()?;
        Some((started, Mutex::new(file)))
    });
}

pub(crate) fn mark(event: &str) {
    if let Some(Some((started, file))) = TRACE.get() {
        if let Ok(mut file) = file.lock() {
            let _ = writeln!(file, "{} {event}", started.elapsed().as_millis());
        }
    }
}
