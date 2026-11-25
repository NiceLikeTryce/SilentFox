use cove_native::extensions::Addons;
use image::{ImageFormat, ImageReader, RgbaImage};
use native_windows_gui as nwg;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::result::Result::Ok;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use url::Url;
use windows_sys::Win32::{Foundation::RECT, Graphics::GdiPlus::*};

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
pub enum Background {
    #[default]
    Theme,
    Color(u32),
    Image(String),
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Location {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}
pub struct Reading {
    pub celsius: f64,
    pub condition: &'static str,
}
impl Reading {
    pub fn label(&self, location: &Location, fahrenheit: bool) -> String {
        let (number, unit) = if fahrenheit {
            (self.celsius * 1.8 + 32.0, "F")
        } else {
            (self.celsius, "C")
        };
        format!(
            "{number:.0}°{unit}  ·  {}  ·  {}",
            self.condition, location.name
        )
    }
}

pub struct Bitmap {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}
impl Bitmap {
    pub fn tab_favicon(bytes: &[u8]) -> Option<Self> {
        let image = decode(bytes, 512, 4 << 20)?;
        let image = if image.width().max(image.height()) > 32 {
            image.resize(32, 32, image::imageops::FilterType::Lanczos3)
        } else {
            image
        };
        Some(Self::new(image.into_rgba8()))
    }

    pub fn cove_logo() -> Option<Self> {
        image::load_from_memory_with_format(include_bytes!("../../cove.ico"), ImageFormat::Ico)
            .ok()
            .map(|logo| Self::new(logo.into_rgba8()))
    }
    fn new(image: RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Self {
            width: width as i32,
            height: height as i32,
            pixels,
        }
    }
    pub unsafe fn paint_icon(&self, dc: isize, mut slot: RECT) -> bool {
        let width = slot.right - slot.left;
        let height = slot.bottom - slot.top;
        if self.width < width && self.height < height {
            slot.left += (width - self.width) / 2;
            slot.top += (height - self.height) / 2;
            slot.right = slot.left + self.width;
            slot.bottom = slot.top + self.height;
        }
        self.paint(dc, slot, false)
    }
    pub unsafe fn paint(&self, dc: isize, rect: RECT, cover: bool) -> bool {
        self.draw(dc, rect, cover, false)
    }

    pub unsafe fn paint_bookmark_icon(&self, dc: isize, rect: RECT) -> bool {
        self.draw(dc, rect, false, true)
    }

    unsafe fn draw(&self, dc: isize, rect: RECT, cover: bool, sample_edges: bool) -> bool {
        let mut image = std::ptr::null_mut();
        if GdipCreateBitmapFromScan0(
            self.width,
            self.height,
            self.width * 4,
            0x26200A,
            self.pixels.as_ptr(),
            &mut image,
        ) != 0
        {
            return false;
        }
        let mut graphics = std::ptr::null_mut();
        let result = if GdipCreateFromHDC(dc, &mut graphics) == 0 {
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            let sx = width as f32 / self.width as f32;
            let sy = height as f32 / self.height as f32;
            let scale = if cover { sx.max(sy) } else { sx.min(sy) };
            let w = (scale * self.width as f32).round() as i32;
            let h = (scale * self.height as f32).round() as i32;
            GdipSetClipRectI(
                graphics,
                rect.left,
                rect.top,
                width,
                height,
                CombineModeIntersect,
            );
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            let x = rect.left + (width - w) / 2;
            let y = rect.top + (height - h) / 2;
            let mut attributes = std::ptr::null_mut();
            let painted = if sample_edges && GdipCreateImageAttributes(&mut attributes) == 0 {
                GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
                GdipSetImageAttributesWrapMode(attributes, WrapModeTileFlipXY, 0, 0);
                let result = GdipDrawImageRectRectI(
                    graphics,
                    image,
                    x,
                    y,
                    w,
                    h,
                    0,
                    0,
                    self.width,
                    self.height,
                    UnitPixel,
                    attributes,
                    0,
                    std::ptr::null_mut(),
                );
                GdipDisposeImageAttributes(attributes);
                result == 0
            } else {
                GdipDrawImageRectI(graphics, image, x, y, w, h) == 0
            };
            GdipDeleteGraphics(graphics);
            painted
        } else {
            false
        };
        GdipDisposeImage(image);
        result
    }
}
fn profile_dir(name: &str) -> std::io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(name))
}
fn decode(bytes: &[u8], max: u32, allocation: u64) -> Option<image::DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max);
    limits.max_image_height = Some(max);
    limits.max_alloc = Some(allocation);
    reader.limits(limits);
    reader.decode().ok()
}
fn cache_image(image: &RgbaImage, directory: &Path, name: &str) {
    if fs::create_dir_all(directory).is_ok() {
        if let Ok(mut staged) = tempfile::NamedTempFile::new_in(directory) {
            let write = image::DynamicImage::ImageRgba8(image.clone())
                .write_to(&mut staged, ImageFormat::Png);
            if write.is_ok() && staged.flush().is_ok() {
                let _ = staged.persist(directory.join(format!("{name}.png")));
            }
        }
    }
}
pub fn save_wallpaper(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > 32 << 20 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let key = format!("{:x}", Sha256::digest(&bytes));
    let folder = profile_dir("cove-new-tab-images").ok()?;
    let image = decode(&bytes, 8000, 96 << 20)?
        .thumbnail(1920, 1920)
        .into_rgba8();
    cache_image(&image, &folder, &key);
    folder.join(format!("{key}.png")).is_file().then_some(key)
}
pub fn wallpaper(key: &str) -> Option<Bitmap> {
    if key.len() != 64 || !key.bytes().all(|value| value.is_ascii_hexdigit()) {
        return None;
    }
    let path = profile_dir("cove-new-tab-images")
        .ok()?
        .join(format!("{key}.png"));
    if fs::metadata(&path).ok()?.len() > 18 << 20 {
        return None;
    }
    Some(Bitmap::new(
        decode(&fs::read(path).ok()?, 1920, 20 << 20)?.into_rgba8(),
    ))
}

fn origin(url: &str) -> Option<Url> {
    let parsed = crate::url_drop::parse(url)?;
    Url::parse(&parsed.origin().ascii_serialization()).ok()
}
fn icon_url(
    agent: &ureq::Agent,
    base: &Url,
    target: &Url,
    addons: &Addons,
    limit: u64,
    prefix: bool,
) -> Option<Vec<u8>> {
    let mut next = target.clone();
    for _ in 0..4 {
        if next.origin() != base.origin() || addons.blocked(&next) {
            return None;
        }
        let mut response = agent
            .get(next.as_str())
            .header("User-Agent", "Mozilla/5.0")
            .call()
            .ok()?;
        if response.status().is_redirection() {
            next = next
                .join(response.headers().get("Location")?.to_str().ok()?)
                .ok()?;
        } else if response.status().is_success() {
            if prefix {
                let mut bytes = Vec::new();
                response
                    .body_mut()
                    .as_reader()
                    .take(limit)
                    .read_to_end(&mut bytes)
                    .ok()?;
                return Some(bytes);
            }
            return response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .ok();
        } else {
            return None;
        }
    }
    None
}
fn favicon(agent: &ureq::Agent, base: &Url, addons: &Addons) -> Option<Bitmap> {
    const ICON_SIDE: u32 = 128;
    let folder = profile_dir("cove-favicons").ok()?;
    let key = format!("{:x}", Sha256::digest(base.as_str().as_bytes()));
    let high_key = format!("{key}-{ICON_SIDE}");
    let cached = |name: &str| {
        let bytes = fs::read(folder.join(format!("{name}.png"))).ok()?;
        decode(&bytes, ICON_SIDE, 256 << 10).map(|image| image.into_rgba8())
    };
    if let Some(image) = cached(&high_key) {
        return Some(Bitmap::new(image));
    }

    let mut candidates = Vec::new();
    if let Some(html) = icon_url(agent, base, base, addons, 256 << 10, true) {
        let html = scraper::Html::parse_document(&String::from_utf8_lossy(&html));
        let selector = scraper::Selector::parse(
            "head link[rel~=icon][href], head link[rel~=apple-touch-icon][href]",
        )
        .unwrap();
        for link in html.select(&selector).take(32) {
            let tag = link.value();
            let Some(target) = tag.attr("href").and_then(|href| base.join(href).ok()) else {
                continue;
            };
            if target.origin() != base.origin() {
                continue;
            }
            let vector = tag.attr("type") == Some("image/svg+xml")
                || target.path().to_ascii_lowercase().ends_with(".svg");
            let size = tag
                .attr("sizes")
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|size| size.split_once('x'))
                .filter_map(|(w, h)| Some(w.parse::<u32>().ok()?.min(h.parse::<u32>().ok()?)))
                .max()
                .unwrap_or_else(|| {
                    if tag.attr("rel") == Some("apple-touch-icon") {
                        180
                    } else {
                        48
                    }
                });
            candidates.push((vector, size, target));
        }
    }
    candidates.sort_by_key(|(vector, size, _)| std::cmp::Reverse((*vector, *size)));
    let default = base.join("/favicon.ico").ok()?;
    let mut best: Option<RgbaImage> = None;
    let mut visited = std::collections::HashSet::new();
    for (vector, _, url) in candidates.into_iter().take(5).chain([(false, 0, default)]) {
        if !visited.insert(url.clone()) {
            continue;
        }
        let Some(bytes) = icon_url(agent, base, &url, addons, 512 << 10, false) else {
            continue;
        };
        let image = if vector {
            crate::theme_artwork::svg_icon(&bytes, ICON_SIDE)
        } else {
            decode(&bytes, 1024, 8 << 20).map(|image| {
                image
                    .resize(
                        ICON_SIDE.min(image.width()),
                        ICON_SIDE.min(image.height()),
                        image::imageops::FilterType::Lanczos3,
                    )
                    .into_rgba8()
            })
        };
        let Some(image) = image else {
            continue;
        };
        let side = image.width().min(image.height());
        if best
            .as_ref()
            .is_none_or(|old| side > old.width().min(old.height()))
        {
            best = Some(image);
            if side >= 96 {
                break;
            }
        }
    }
    if let Some(image) = best {
        cache_image(&image, &folder, &high_key);
        Some(Bitmap::new(image))
    } else {
        cached(&key).map(Bitmap::new)
    }
}

fn client(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}
fn json(mut url: Url, query: &[(&str, &str)]) -> Result<Value, String> {
    url.query_pairs_mut().extend_pairs(query.iter().copied());
    let mut response = client(8)
        .get(url.as_str())
        .call()
        .map_err(|error| error.to_string())?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(128 << 10)
        .read_to_vec()
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}
fn find_places(term: &str) -> Result<Vec<Location>, String> {
    let url = Url::parse("https://geocoding-api.open-meteo.com/v1/search").unwrap();
    let data = json(url, &[("name", term), ("count", "8"), ("language", "en")])?;
    Ok(data["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|place| {
            let name = [
                place["name"].as_str(),
                place["admin1"].as_str(),
                place["country"].as_str(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
            Some(Location {
                name,
                latitude: place["latitude"].as_f64()?,
                longitude: place["longitude"].as_f64()?,
            })
        })
        .collect())
}
fn get_forecast(location: &Location) -> Result<Reading, String> {
    let url = Url::parse("https://api.open-meteo.com/v1/forecast").unwrap();
    let data = json(
        url,
        &[
            ("latitude", &location.latitude.to_string()),
            ("longitude", &location.longitude.to_string()),
            ("current", "temperature_2m,weather_code"),
        ],
    )?;
    let reading = &data["current"];
    let celsius = reading["temperature_2m"]
        .as_f64()
        .ok_or("Temperature unavailable.")?;
    let condition = match reading["weather_code"].as_i64() {
        Some(0) => "Clear",
        Some(1 | 2) => "Partly cloudy",
        Some(3) => "Cloudy",
        Some(45 | 48) => "Fog",
        Some(71..=77 | 85 | 86) => "Snow",
        Some(95..=99) => "Thunderstorms",
        Some(51..=67 | 80..=82) => "Rain",
        _ => "Current weather",
    };
    Ok(Reading { celsius, condition })
}

pub enum Event {
    Icons(Vec<(String, Option<Bitmap>)>),
    BookmarkTitle(crate::bookmarks::Bookmark, String),
    Places(Result<Vec<Location>, String>),
    Forecast(Location, Result<Reading, String>),
}
pub struct PageData {
    icons: RefCell<HashMap<String, Option<Bitmap>>>,
    pub weather: RefCell<Option<(Location, Result<Reading, String>)>>,
    last_forecast: RefCell<Option<(Location, Instant)>>,
    finding: Cell<bool>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
}
impl Default for PageData {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            icons: Default::default(),
            weather: Default::default(),
            last_forecast: Default::default(),
            finding: Default::default(),
            tx,
            rx,
        }
    }
}
impl PageData {
    pub fn load_bookmark_title(
        &self,
        mark: crate::bookmarks::Bookmark,
        addons: &Addons,
        notice: nwg::NoticeSender,
    ) {
        let tx = self.tx.clone();
        let addons = addons.clone();
        std::thread::spawn(move || {
            let Some(url) = crate::url_drop::parse(&mark.url) else {
                return;
            };
            let Some(bytes) = icon_url(&client(4), &url, &url, &addons, 256 << 10, true) else {
                return;
            };
            let html = scraper::Html::parse_document(&String::from_utf8_lossy(&bytes));
            let selector = scraper::Selector::parse("head title").unwrap();
            if let Some(title) = html.select(&selector).next() {
                let title: String = title.text().collect();
                if !title.trim().is_empty() && tx.send(Event::BookmarkTitle(mark, title)).is_ok() {
                    notice.notice();
                }
            }
        });
    }
    pub fn load_icons<'a>(
        &self,
        sites: impl IntoIterator<Item = &'a str>,
        addons: &Addons,
        notice: nwg::NoticeSender,
    ) {
        let mut icons = self.icons.borrow_mut();
        let mut urls = Vec::new();
        for url in sites.into_iter().take(48).filter_map(origin) {
            if let std::collections::hash_map::Entry::Vacant(entry) = icons.entry(url.to_string()) {
                entry.insert(None);
                urls.push(url);
            }
        }
        drop(icons);
        if urls.is_empty() {
            return;
        }
        let addons = addons.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let agent = client(2);
            for url in urls {
                let icon = favicon(&agent, &url, &addons);
                if tx
                    .send(Event::Icons(vec![(url.to_string(), icon)]))
                    .is_err()
                {
                    return;
                }
                notice.notice();
            }
        });
    }
    pub fn store_icons(&self, icons: Vec<(String, Option<Bitmap>)>) {
        self.icons.borrow_mut().extend(icons);
    }
    pub fn with_icon(&self, url: &str, draw: impl FnOnce(Option<&Bitmap>)) {
        let origin = origin(url);
        let icons = self.icons.borrow();
        draw(
            origin
                .as_ref()
                .and_then(|url| icons.get(url.as_str()))
                .and_then(Option::as_ref),
        );
    }
    pub fn lookup(&self, term: String, notice: nwg::NoticeSender) {
        if self.finding.replace(true) {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if tx.send(Event::Places(find_places(&term))).is_ok() {
                notice.notice();
            }
        });
    }
    pub fn forecast(&self, location: &Location, notice: nwg::NoticeSender) {
        if self
            .last_forecast
            .borrow()
            .as_ref()
            .is_some_and(|(old, instant)| {
                old == location && instant.elapsed() < Duration::from_secs(900)
            })
        {
            return;
        }
        self.last_forecast
            .replace(Some((location.clone(), Instant::now())));
        let tx = self.tx.clone();
        let location = location.clone();
        std::thread::spawn(move || {
            let reading = get_forecast(&location);
            if tx.send(Event::Forecast(location, reading)).is_ok() {
                notice.notice();
            }
        });
    }
    pub fn next(&self) -> Option<Event> {
        let event = self.rx.try_recv().ok()?;
        if matches!(event, Event::Places(_)) {
            self.finding.set(false);
        }
        Some(event)
    }
}
