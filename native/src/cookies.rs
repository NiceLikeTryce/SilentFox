use rusqlite::{params, Connection, Error, ErrorCode, OpenFlags, TransactionBehavior};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub fn clear_tracking(profile: &Path) -> rusqlite::Result<()> {
    let database = profile.join("EBWebView/Default/Network/Cookies");
    if !database.is_file() {
        return Ok(());
    }

    // Wait for WebView2 to release its database lock after closing the last view.
    // If another SilentFox process still holds the profile, cleanup runs when it exits.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match delete_tracking(&database) {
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
    // Dedicated ad and measurement hosts. General account domains are mixed use.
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
