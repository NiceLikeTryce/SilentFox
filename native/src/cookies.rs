use rusqlite::{params, Connection, Error, ErrorCode, OpenFlags, TransactionBehavior};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieRecord {
    pub domain: String,
    pub name: String,
    pub path: String,
    pub is_session: bool,
    pub is_secure: bool,
    pub is_http_only: bool,
    pub expires_unix: Option<i64>,
}

fn with_retry<T>(
    database: &Path,
    mut op: impl FnMut(&Path) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match op(database) {
            Err(Error::SqliteFailure(error, _))
                if matches!(
                    error.code,
                    ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked | ErrorCode::CannotOpen
                ) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

pub fn clear_tracking(profile: &Path) -> rusqlite::Result<()> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(());
    }
    with_retry(&database, delete_tracking)
}

pub fn clear_all_offline(profile: &Path) -> rusqlite::Result<()> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(());
    }
    with_retry(&database, |db| {
        let mut connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        tx.execute("DELETE FROM cookies", [])?;
        tx.commit()
    })
}

pub fn list_offline(profile: &Path) -> rusqlite::Result<Vec<CookieRecord>> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let connection = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_millis(100))?;
    let mut stmt = connection.prepare(
        "SELECT host_key, name, path, is_secure, is_httponly, is_persistent, expires_utc
         FROM cookies ORDER BY host_key, name",
    )?;
    let rows = stmt.query_map([], |row| {
        let is_persistent: i64 = row.get(5).unwrap_or(0);
        let chrome_us: i64 = row.get(6).unwrap_or(0);
        // Chrome stores expires_utc as microseconds since 1601-01-01.
        let unix = if is_persistent != 0 && chrome_us > 11_644_473_600_000_000 {
            Some((chrome_us - 11_644_473_600_000_000) / 1_000_000)
        } else {
            None
        };
        Ok(CookieRecord {
            domain: row.get(0)?,
            name: row.get(1)?,
            path: row.get(2)?,
            is_secure: row.get::<_, i64>(3).unwrap_or(0) != 0,
            is_http_only: row.get::<_, i64>(4).unwrap_or(0) != 0,
            is_session: is_persistent == 0,
            expires_unix: unix,
        })
    })?;
    Ok(rows.filter_map(Result::ok).collect())
}

pub fn delete_site_offline(profile: &Path, site: &str) -> rusqlite::Result<usize> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(0);
    }
    let target = site.trim().trim_matches('.').to_ascii_lowercase();
    with_retry(&database, move |db| {
        let mut connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        let hosts: Vec<String> = {
            let mut stmt = tx.prepare("SELECT DISTINCT host_key FROM cookies")?;
            let found: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .filter_map(Result::ok)
                .filter(|h| {
                    let clean = h.trim().trim_matches('.').to_ascii_lowercase();
                    clean == target
                        || clean
                            .strip_suffix(&target)
                            .is_some_and(|p| p.ends_with('.'))
                })
                .collect();
            found
        };
        let mut removed = 0;
        {
            let mut del = tx.prepare("DELETE FROM cookies WHERE host_key = ?1")?;
            for host in hosts {
                removed += del.execute(params![host])?;
            }
        }
        tx.commit()?;
        Ok(removed)
    })
}

pub fn delete_single_offline(
    profile: &Path,
    domain: &str,
    name: &str,
    path: &str,
) -> rusqlite::Result<usize> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(0);
    }
    with_retry(&database, |db| {
        let mut connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        let removed = tx.execute(
            "DELETE FROM cookies WHERE host_key = ?1 AND name = ?2 AND path = ?3",
            params![domain, name, path],
        )?;
        tx.commit()?;
        Ok(removed)
    })
}

fn delete_tracking(database: &Path) -> rusqlite::Result<()> {
    let mut connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.busy_timeout(Duration::from_millis(100))?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
    let mut matches = Vec::new();
    {
        let mut statement = transaction.prepare("SELECT DISTINCT host_key, name FROM cookies")?;
        let keys = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for key in keys {
            let (host, name) = key?;
            if tracking_cookie(&host, &name) {
                matches.push((host, name));
            }
        }
    }
    {
        let mut delete =
            transaction.prepare("DELETE FROM cookies WHERE host_key = ?1 AND name = ?2")?;
        for (host, name) in matches {
            delete.execute(params![host, name])?;
        }
    }
    transaction.commit()
}

fn tracking_cookie(domain: &str, name: &str) -> bool {
    const TRACKER_DOMAINS: &[&str] = &[
        "adform.net",
        "adnxs.com",
        "adsrvr.org",
        "demdex.net",
        "doubleclick.net",
        "google-analytics.com",
        "googlesyndication.com",
        "mathtag.com",
        "rlcdn.com",
        "scorecardresearch.com",
    ];
    const TRACKER_NAMES: &[&str] = &[
        "_ga",
        "_gid",
        "_gat",
        "_gac",
        "_gcl_au",
        "_gcl_aw",
        "_gcl_dc",
        "_gcl_gs",
        "__utma",
        "__utmb",
        "__utmc",
        "__utmt",
        "__utmv",
        "__utmz",
        "_fbp",
        "_fbc",
        "_clck",
        "_clsk",
        "_uetsid",
        "_uetvid",
        "_ttp",
        "hubspotutk",
        "__hstc",
        "__hssc",
        "__hssrc",
    ];
    let domain = domain.trim_matches('.');
    TRACKER_DOMAINS.iter().any(|&tracker| {
        domain == tracker
            || domain
                .strip_suffix(tracker)
                .is_some_and(|prefix| prefix.ends_with('.'))
    }) || TRACKER_NAMES.contains(&name)
        || name.strip_prefix("_ga_").is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        })
        || ["_hjSession_", "_hjSessionUser_"].iter().any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
        })
}
