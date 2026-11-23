use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
};
use url::Url;

pub fn read(folder: &Path) -> io::Result<Vec<Url>> {
    let path = folder.join("cove-bookmarks.json");
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() > 2 * 1024 * 1024 {
        return Err(io::Error::other("Bookmark file exceeds 2 MiB."));
    }
    let addresses: Vec<String> = serde_json::from_reader(file)?;
    addresses
        .iter()
        .map(|s| cove_native::destination(s, None).map_err(io::Error::other))
        .collect()
}

pub fn toggle(folder: &Path, url: &Url) -> io::Result<Vec<Url>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("cove-bookmarks.lock"))?;
    lock.lock()?;
    let mut urls = read(folder)?;
    if let Some(i) = urls.iter().position(|u| u == url) {
        urls.remove(i);
    } else {
        urls.push(url.clone());
    }
    let bytes = serde_json::to_vec_pretty(&urls.iter().map(Url::as_str).collect::<Vec<_>>())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(io::Error::other("Bookmark file exceeds 2 MiB."));
    }
    let temp = folder.join(format!("cove-bookmarks-{}.tmp", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(temp, folder.join("cove-bookmarks.json"))?;
    Ok(urls)
}
