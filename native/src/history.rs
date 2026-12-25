use rusqlite::{params, Connection};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

pub(super) enum WriteJob {
    Remember(Url),
    Title(Url, String),
    AddressChoice(String),
    Flush(mpsc::Sender<()>),
}

pub(super) struct BackgroundStore {
    tx: mpsc::Sender<WriteJob>,
}

impl BackgroundStore {
    pub(super) fn spawn(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<WriteJob>();
        let _ = std::thread::Builder::new()
            .name("SilentFox background store".into())
            .spawn(move || {
                let mut db = open(&dir).ok();
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    while let Ok(more) = rx.try_recv() {
                        batch.push(more);
                    }
                    let mut pending_choices: Vec<String> = Vec::new();
                    let mut acks: Vec<mpsc::Sender<()>> = Vec::new();
                    for job in batch {
                        match job {
                            WriteJob::Remember(url) => {
                                if db.is_none() {
                                    db = open(&dir).ok();
                                }
                                if let Some(conn) = &db {
                                    let _ = remember(conn, &url);
                                }
                            }
                            WriteJob::Title(url, title_text) => {
                                if db.is_none() {
                                    db = open(&dir).ok();
                                }
                                if let Some(conn) = &db {
                                    let _ = title(conn, &url, &title_text);
                                }
                            }
                            WriteJob::AddressChoice(url) => {
                                pending_choices.push(url);
                            }
                            WriteJob::Flush(ack) => acks.push(ack),
                        }
                    }
                    if !pending_choices.is_empty() {
                        let _ = crate::personalize::Prefs::update(&dir, |prefs| {
                            for url in &pending_choices {
                                prefs.remember_address_choice(url);
                            }
                        });
                    }
                    for ack in acks {
                        let _ = ack.send(());
                    }
                }
            });
        Self { tx }
    }

    pub(super) fn remember(&self, url: Url) {
        let _ = self.tx.send(WriteJob::Remember(url));
    }

    pub(super) fn title(&self, url: Url, text: String) {
        let _ = self.tx.send(WriteJob::Title(url, text));
    }

    pub(super) fn address_choice(&self, url: String) {
        let _ = self.tx.send(WriteJob::AddressChoice(url));
    }

    pub(super) fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(WriteJob::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

pub(super) fn normalize_site(host: &str) -> String {
    let trimmed = host.trim().trim_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "localhost" || trimmed.parse::<std::net::IpAddr>().is_ok() {
        return trimmed;
    }
    let parts: Vec<&str> = trimmed.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return parts.join(".");
    }
    let tail2 = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    const TWO_PART_TLDS: &[&str] = &[
        "co.uk", "org.uk", "gov.uk", "ac.uk", "me.uk", "com.au", "net.au", "org.au", "co.jp",
        "ne.jp", "or.jp", "com.br", "com.mx", "co.nz", "co.kr", "com.cn", "com.tw", "com.hk",
        "co.in", "co.za", "com.sg", "com.tr", "com.ar",
    ];
    if TWO_PART_TLDS.contains(&tail2.as_str()) && parts.len() >= 3 {
        parts[parts.len() - 3..].join(".")
    } else {
        tail2
    }
}

pub(super) fn host_matches_site(candidate: &str, site: &str) -> bool {
    let c = candidate.trim().trim_matches('.').to_ascii_lowercase();
    let s = site.trim().trim_matches('.').to_ascii_lowercase();
    if c.is_empty() || s.is_empty() {
        return false;
    }
    c == s || c.strip_suffix(&s).is_some_and(|prefix| prefix.ends_with('.'))
}

pub(super) fn url_site(raw_url: &str) -> Option<String> {
    let host = Url::parse(raw_url).ok()?.host_str()?.to_owned();
    let site = normalize_site(&host);
    (!site.is_empty()).then_some(site)
}

pub(super) fn open(dir: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(dir.join("silentfox-history.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA temp_store=MEMORY;
         PRAGMA cache_size=-8000;
         PRAGMA mmap_size=33554432;
         PRAGMA secure_delete=ON;
         CREATE TABLE IF NOT EXISTS visits (
             url TEXT PRIMARY KEY, title TEXT NOT NULL, visited INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS visit_order ON visits(visited DESC);",
    )?;
    Ok(db)
}

pub(super) fn remember(db: &Connection, url: &Url) -> rusqlite::Result<()> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    db.execute(
        "INSERT INTO visits VALUES (?1, '', ?2)
         ON CONFLICT(url) DO UPDATE SET visited = excluded.visited",
        params![url.as_str(), time],
    )?;
    Ok(())
}

pub(super) fn title(db: &Connection, url: &Url, title: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE visits SET title = ?1 WHERE url = ?2",
        params![title, url.as_str()],
    )?;
    Ok(())
}

pub(super) fn delete_url(db: &Connection, url: &str) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM visits WHERE url = ?1", params![url])
}

pub(super) fn delete_site(db: &Connection, site: &str) -> rusqlite::Result<usize> {
    let mut stmt = db.prepare("SELECT url FROM visits")?;
    let urls: Vec<String> = stmt
        .query_map([], |row| row.get(0))?
        .filter_map(Result::ok)
        .filter(|raw: &String| {
            Url::parse(raw)
                .ok()
                .and_then(|u| u.host_str().map(|h| host_matches_site(h, site)))
                .unwrap_or(false)
        })
        .collect();
    drop(stmt);
    let mut removed = 0;
    let mut del = db.prepare("DELETE FROM visits WHERE url = ?1")?;
    for url in urls {
        removed += del.execute(params![url])?;
    }
    Ok(removed)
}

pub(super) fn delete_since(db: &Connection, since_secs: Option<f64>) -> rusqlite::Result<usize> {
    if let Some(start_secs) = since_secs {
        db.execute(
            "DELETE FROM visits WHERE visited >= ?1",
            params![(start_secs * 1000.0) as i64],
        )
    } else {
        db.execute("DELETE FROM visits", [])
    }
}

pub(super) fn prune_older_than_days(db: &Connection, days: u32) -> rusqlite::Result<usize> {
    if days == 0 {
        return Ok(0);
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let cutoff = now_ms.saturating_sub(i64::from(days) * 86_400_000);
    db.execute("DELETE FROM visits WHERE visited < ?1", params![cutoff])
}

pub(super) fn site_counts(db: &Connection) -> rusqlite::Result<BTreeMap<String, usize>> {
    let mut stmt = db.prepare("SELECT url FROM visits")?;
    let mut counts = BTreeMap::new();
    for raw in stmt.query_map([], |row| row.get::<_, String>(0))?.flatten() {
        if let Some(site) = url_site(&raw) {
            *counts.entry(site).or_insert(0) += 1;
        }
    }
    Ok(counts)
}

#[derive(Clone)]
pub(super) struct Record {
    pub url: String,
    pub title: String,
    pub date: String,
    pub age: i64,
}

pub(super) fn rows(db: &Connection) -> rusqlite::Result<Vec<Record>> {
    let mut stmt = db.prepare(
        "SELECT url, title, datetime(visited/1000,'unixepoch','localtime'),
                CAST(julianday(date('now','localtime')) - julianday(date(visited/1000,'unixepoch','localtime')) AS INTEGER)
         FROM visits ORDER BY visited DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Record {
            url: row.get(0)?,
            title: row.get(1)?,
            date: row.get(2)?,
            age: row.get(3)?,
        })
    })?;
    rows.collect()
}

#[test]
fn history_survives_reopening_and_can_be_cleared() {
    let folder = tempfile::tempdir().unwrap();
    let url = Url::parse("https://example.org/article").unwrap();
    {
        let db = open(folder.path()).unwrap();
        remember(&db, &url).unwrap();
        title(&db, &url, "An article").unwrap();
    }
    let db = open(folder.path()).unwrap();
    let visits = rows(&db).unwrap();
    assert_eq!(visits[0].title, "An article");
    assert_eq!(visits[0].url, url.as_str());
    db.execute("DELETE FROM visits", []).unwrap();
    assert!(rows(&db).unwrap().is_empty());
}

#[test]
fn per_site_history_deletion_keeps_other_sites() {
    let folder = tempfile::tempdir().unwrap();
    let db = open(folder.path()).unwrap();
    let yt = Url::parse("https://www.youtube.com/watch?v=1").unwrap();
    let yt_sub = Url::parse("https://music.youtube.com/").unwrap();
    let moz = Url::parse("https://www.mozilla.org/en-US/").unwrap();
    remember(&db, &yt).unwrap();
    remember(&db, &yt_sub).unwrap();
    remember(&db, &moz).unwrap();
    assert_eq!(site_counts(&db).unwrap().get("youtube.com"), Some(&2));
    assert_eq!(delete_site(&db, "youtube.com").unwrap(), 2);
    let remaining = rows(&db).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].url, moz.as_str());
}
