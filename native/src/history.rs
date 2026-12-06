use rusqlite::{params, Connection};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

pub(super) fn open(dir: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(dir.join("silentfox-history.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA temp_store=MEMORY;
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
