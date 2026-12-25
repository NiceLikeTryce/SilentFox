use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredStats {
    total: u64,
    trackers: u64,
    ads: u64,
    today: u64,
    day: String,
    domains: HashMap<String, u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PrivacyStatsSnapshot {
    pub today: u64,
    pub session: u64,
    pub total: u64,
    pub trackers: u64,
    pub ads: u64,
    pub top_domains: Vec<(String, u64)>,
}

struct State {
    path: Option<PathBuf>,
    stored: StoredStats,
    session: u64,
    dirty_count: u64,
    last_queued: Instant,
}

enum PersistMsg {
    Write(PathBuf, StoredStats),
    Flush(PathBuf, StoredStats, mpsc::Sender<()>),
}

fn writer() -> &'static mpsc::Sender<PersistMsg> {
    static WRITER: OnceLock<mpsc::Sender<PersistMsg>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<PersistMsg>();
        let _ = std::thread::Builder::new()
            .name("SilentFox stats writer".into())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    let mut acks: Vec<mpsc::Sender<()>> = Vec::new();
                    let mut latest = match msg {
                        PersistMsg::Write(p, s) => (p, s),
                        PersistMsg::Flush(p, s, ack) => {
                            acks.push(ack);
                            (p, s)
                        }
                    };
                    // Coalesce any burst of queued updates into a single disk write.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            PersistMsg::Write(p, s) => latest = (p, s),
                            PersistMsg::Flush(p, s, ack) => {
                                latest = (p, s);
                                acks.push(ack);
                            }
                        }
                    }
                    persist(&latest.0, &latest.1);
                    for ack in acks {
                        let _ = ack.send(());
                    }
                }
            });
        tx
    })
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            path: None,
            stored: StoredStats::default(),
            session: 0,
            dirty_count: 0,
            last_queued: Instant::now(),
        })
    })
}

fn current_day_key() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    format!("day-{days}")
}

fn persist(path: &Path, stored: &StoredStats) {
    if let Ok(bytes) = serde_json::to_vec(stored) {
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

pub fn init(dir: &Path) {
    let path = dir.join("silentfox-privacy-stats.json");
    let mut loaded = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<StoredStats>(&bytes).ok())
        .unwrap_or_default();
    let day = current_day_key();
    if loaded.day != day {
        loaded.day = day;
        loaded.today = 0;
    }
    if let Ok(mut guard) = state().lock() {
        guard.path = Some(path);
        guard.stored = loaded;
        guard.last_queued = Instant::now();
    }
}

pub fn record_block(host: &str, is_tracker: bool) {
    let clean = host
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let Ok(mut guard) = state().lock() else {
        return;
    };
    let day = current_day_key();
    if guard.stored.day != day {
        guard.stored.day = day;
        guard.stored.today = 0;
    }
    guard.session = guard.session.saturating_add(1);
    guard.stored.today = guard.stored.today.saturating_add(1);
    guard.stored.total = guard.stored.total.saturating_add(1);
    if is_tracker {
        guard.stored.trackers = guard.stored.trackers.saturating_add(1);
    } else {
        guard.stored.ads = guard.stored.ads.saturating_add(1);
    }
    if !clean.is_empty()
        && clean.len() <= 128
        && (guard.stored.domains.len() < 256 || guard.stored.domains.contains_key(&clean))
    {
        *guard.stored.domains.entry(clean).or_insert(0) += 1;
    }
    guard.dirty_count = guard.dirty_count.saturating_add(1);
    if guard.dirty_count >= 25 && guard.last_queued.elapsed() >= Duration::from_secs(5) {
        guard.dirty_count = 0;
        guard.last_queued = Instant::now();
        if let Some(path) = guard.path.clone() {
            let snap = guard.stored.clone();
            drop(guard);
            let _ = writer().send(PersistMsg::Write(path, snap));
        }
    }
}

pub fn flush() {
    if let Ok(mut guard) = state().lock() {
        guard.dirty_count = 0;
        guard.last_queued = Instant::now();
        if let Some(path) = guard.path.clone() {
            let snap = guard.stored.clone();
            drop(guard);
            let (ack_tx, ack_rx) = mpsc::channel();
            if writer().send(PersistMsg::Flush(path, snap, ack_tx)).is_ok() {
                let _ = ack_rx.recv_timeout(Duration::from_secs(2));
            }
        }
    }
}

pub fn reset() {
    if let Ok(mut guard) = state().lock() {
        guard.session = 0;
        guard.dirty_count = 0;
        guard.last_queued = Instant::now();
        guard.stored = StoredStats {
            day: current_day_key(),
            ..Default::default()
        };
        if let Some(path) = guard.path.clone() {
            let snap = guard.stored.clone();
            drop(guard);
            let _ = writer().send(PersistMsg::Write(path, snap));
        }
    }
}

pub fn snapshot() -> PrivacyStatsSnapshot {
    let Ok(guard) = state().lock() else {
        return PrivacyStatsSnapshot {
            today: 0,
            session: 0,
            total: 0,
            trackers: 0,
            ads: 0,
            top_domains: Vec::new(),
        };
    };
    let mut domains: Vec<(String, u64)> = guard
        .stored
        .domains
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    domains.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    domains.truncate(8);
    PrivacyStatsSnapshot {
        today: guard.stored.today,
        session: guard.session,
        total: guard.stored.total,
        trackers: guard.stored.trackers,
        ads: guard.stored.ads,
        top_domains: domains,
    }
}
