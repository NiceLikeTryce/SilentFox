use image::{ImageFormat, ImageReader, RgbaImage};
use native_windows_gui as nwg;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use silentfox::extensions::Addons;
use std::result::Result::Ok;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, OnceLock,
    },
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

const MAX_SCALED_BITMAP_CACHE: usize = 96;
type BitmapCacheKey = (u64, i32, i32, bool);
static NEXT_BITMAP_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static SCALED_BITMAP_CACHE: RefCell<HashMap<BitmapCacheKey, *mut GpBitmap>> =
        RefCell::new(HashMap::new());
}

pub fn clear_bitmap_cache() {
    SCALED_BITMAP_CACHE.with(|cache| {
        if let Ok(mut map) = cache.try_borrow_mut() {
            for (_, bmp) in map.drain() {
                if !bmp.is_null() {
                    unsafe {
                        GdipDisposeImage(bmp.cast());
                    }
                }
            }
        }
    });
}

#[derive(Clone)]
pub struct Bitmap {
    id: u64,
    width: i32,
    height: i32,
    pixels: Arc<[u8]>,
}
impl Bitmap {
    pub fn from_rgba(image: RgbaImage) -> Self {
        Self::new(image)
    }

    pub fn tab_favicon(bytes: &[u8]) -> Option<Self> {
        let image = decode(bytes, 512, 4 << 20)?;
        let image = if image.width().max(image.height()) > 32 {
            image.resize(32, 32, image::imageops::FilterType::Lanczos3)
        } else {
            image
        };
        Some(Self::new(image.into_rgba8()))
    }

    pub fn silentfox_logo() -> Option<Self> {
        static LOGO: OnceLock<Option<Bitmap>> = OnceLock::new();
        LOGO.get_or_init(|| {
            image::load_from_memory_with_format(
                include_bytes!("../../silentfox.ico"),
                ImageFormat::Ico,
            )
            .ok()
            .map(|logo| Self::new(logo.into_rgba8()))
        })
        .clone()
    }
    fn new(image: RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Self {
            id: NEXT_BITMAP_ID.fetch_add(1, Ordering::Relaxed),
            width: width as i32,
            height: height as i32,
            pixels: Arc::from(pixels),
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
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 || self.width <= 0 || self.height <= 0 {
            return false;
        }
        let sx = width as f32 / self.width as f32;
        let sy = height as f32 / self.height as f32;
        let scale = if cover { sx.max(sy) } else { sx.min(sy) };
        let w = (scale * self.width as f32).round().max(1.0) as i32;
        let h = (scale * self.height as f32).round().max(1.0) as i32;
        let x = rect.left + (width - w) / 2;
        let y = rect.top + (height - h) / 2;

        // Cache small UI icons, favicons, and logos (skip large wallpapers which already have CachedWallpaper).
        let cacheable = !cover && w <= 128 && h <= 128;
        let cache_key = (self.id, w, h, sample_edges);
        if cacheable {
            let cached =
                SCALED_BITMAP_CACHE.with(|cache| cache.borrow().get(&cache_key).copied());
            if let Some(bmp) = cached {
                let mut graphics = std::ptr::null_mut();
                if GdipCreateFromHDC(dc, &mut graphics) == 0 {
                    GdipSetClipRectI(
                        graphics,
                        rect.left,
                        rect.top,
                        width,
                        height,
                        CombineModeIntersect,
                    );
                    let ok = GdipDrawImageI(graphics, bmp.cast(), x, y) == 0;
                    GdipDeleteGraphics(graphics);
                    return ok;
                }
            }
        }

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
        if cacheable {
            const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
            let mut scaled: *mut GpBitmap = std::ptr::null_mut();
            if GdipCreateBitmapFromScan0(
                w,
                h,
                0,
                PIXEL_FORMAT_32BPP_PARGB,
                std::ptr::null_mut(),
                &mut scaled,
            ) == 0
                && !scaled.is_null()
            {
                let mut sg = std::ptr::null_mut();
                if GdipGetImageGraphicsContext(scaled.cast(), &mut sg) == 0 && !sg.is_null() {
                    GdipGraphicsClear(sg, 0);
                    GdipSetInterpolationMode(sg, InterpolationModeHighQualityBicubic);
                    let mut attributes = std::ptr::null_mut();
                    let drew = if sample_edges && GdipCreateImageAttributes(&mut attributes) == 0 {
                        GdipSetPixelOffsetMode(sg, PixelOffsetModeHalf);
                        GdipSetImageAttributesWrapMode(attributes, WrapModeTileFlipXY, 0, 0);
                        let res = GdipDrawImageRectRectI(
                            sg,
                            image,
                            0,
                            0,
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
                        res == 0
                    } else {
                        GdipDrawImageRectI(sg, image, 0, 0, w, h) == 0
                    };
                    GdipDeleteGraphics(sg);
                    if drew {
                        GdipDisposeImage(image);
                        let mut graphics = std::ptr::null_mut();
                        let painted = if GdipCreateFromHDC(dc, &mut graphics) == 0 {
                            GdipSetClipRectI(
                                graphics,
                                rect.left,
                                rect.top,
                                width,
                                height,
                                CombineModeIntersect,
                            );
                            let res = GdipDrawImageI(graphics, scaled.cast(), x, y) == 0;
                            GdipDeleteGraphics(graphics);
                            res
                        } else {
                            false
                        };
                        SCALED_BITMAP_CACHE.with(|cache| {
                            let mut map = cache.borrow_mut();
                            if map.len() >= MAX_SCALED_BITMAP_CACHE {
                                for (_, old) in map.drain() {
                                    if !old.is_null() {
                                        GdipDisposeImage(old.cast());
                                    }
                                }
                            }
                            if let Some(old) = map.insert(cache_key, scaled) {
                                if !old.is_null() {
                                    GdipDisposeImage(old.cast());
                                }
                            }
                        });
                        return painted;
                    }
                }
                GdipDisposeImage(scaled.cast());
            }
        }
        let mut graphics = std::ptr::null_mut();
        let result = if GdipCreateFromHDC(dc, &mut graphics) == 0 {
            GdipSetClipRectI(
                graphics,
                rect.left,
                rect.top,
                width,
                height,
                CombineModeIntersect,
            );
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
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
    let key = silentfox::sha256_hex(&bytes);
    let folder = profile_dir("silentfox-new-tab-images").ok()?;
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
    let path = profile_dir("silentfox-new-tab-images")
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
fn icon_page(url: &str) -> Option<Url> {
    let mut page = crate::url_drop::parse(url)?;
    page.set_query(None);
    page.set_fragment(None);
    Some(page)
}

fn resource_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

struct IconRequests<'a> {
    same_origin: &'a ureq::Agent,
    public: Option<&'a ureq::Agent>,
    site: &'a Url,
    addons: &'a Addons,
}

impl IconRequests<'_> {
    fn fetch(&self, target: &Url, limit: u64, kind: &str) -> Option<(Url, Vec<u8>)> {
        let mut next = target.clone();
        for _ in 0..4 {
            if !resource_url(&next)
                || self.addons.blocked(&next)
                || self.addons.network_blocked(&next, self.site, kind)
            {
                return None;
            }
            let agent = if next.origin() == self.site.origin() {
                self.same_origin
            } else {
                self.public?
            };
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
                let bytes = if kind == "document" {
                    let mut bytes = Vec::new();
                    response
                        .body_mut()
                        .as_reader()
                        .take(limit)
                        .read_to_end(&mut bytes)
                        .ok()?;
                    bytes
                } else {
                    response
                        .body_mut()
                        .with_config()
                        .limit(limit)
                        .read_to_vec()
                        .ok()?
                };
                return Some((next, bytes));
            } else {
                return None;
            }
        }
        None
    }
}

// Third-party image URLs can come from untrusted metadata. Restrict their
// actual connections to public addresses without borrowing browser cookies.
#[derive(Debug)]
struct PublicIconResolver;

impl ureq::unversioned::resolver::Resolver for PublicIconResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let resolved = silentfox::secure_dns::resolve(uri, config, timeout)?;
        let mut public = self.empty();
        for address in resolved
            .into_iter()
            .filter(|address| public_address(address.ip()))
        {
            public.push(*address);
        }
        if public.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(public)
        }
    }
}

fn public_address(address: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            a != 0
                && a < 224
                && !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 192 && b == 0 && c == 0)
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return public_address(IpAddr::V4(mapped));
            }
            let [a, b, ..] = ip.segments();
            a & 0xe000 == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b == 0 || b == 0xdb8))
        }
    }
}

#[test]
fn third_party_icon_requests_use_public_addresses() {
    for address in [
        "127.0.0.1",
        "10.0.0.1",
        "100.64.0.1",
        "169.254.169.254",
        "::1",
        "::ffff:192.168.1.5",
        "fd00::1",
    ] {
        assert!(!public_address(address.parse().unwrap()));
    }
    for address in ["93.184.215.14", "2606:4700::1111"] {
        assert!(public_address(address.parse().unwrap()));
    }
}
const ICON_SIDE: u32 = 128;
const LARGE_ICON: u32 = 96;

fn icon_candidate(
    base: &Url,
    href: &str,
    mime: Option<&str>,
    sizes: Option<&str>,
    fallback: u32,
) -> Option<(bool, u32, Url)> {
    let target = base.join(href).ok()?;
    if !resource_url(&target) {
        return None;
    }
    let vector =
        mime == Some("image/svg+xml") || target.path().to_ascii_lowercase().ends_with(".svg");
    let size = sizes
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|size| size.split_once(['x', 'X']))
        .filter_map(|(w, h)| Some(w.parse::<u32>().ok()?.min(h.parse::<u32>().ok()?)))
        .max()
        .unwrap_or(fallback);
    Some((vector, size, target))
}

fn manifest_icons(base: &Url, bytes: &[u8]) -> Vec<(bool, u32, Url)> {
    let Ok(manifest) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    manifest["icons"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .filter_map(|icon| {
            if !icon["purpose"]
                .as_str()
                .unwrap_or("any")
                .split_whitespace()
                .any(|purpose| purpose == "any")
            {
                return None;
            }
            icon_candidate(
                base,
                icon["src"].as_str()?,
                icon["type"].as_str(),
                icon["sizes"].as_str(),
                48,
            )
        })
        .collect()
}

#[test]
fn shortcut_icons_resolve_manifest_paths_and_ignore_unusable_images() {
    let base = Url::parse("https://example.com/assets/site.webmanifest").unwrap();
    let icons = manifest_icons(
        &base,
        br#"{"icons":[
        {"src":"icon.png","sizes":"32x32 192x192"},
        {"src":"../logo.svg","sizes":"any"},
        {"src":"mono.png","sizes":"512x512","purpose":"monochrome"},
        {"src":"https://example.org/cdn.png","sizes":"512x512"},
        {"src":"http://example.org/insecure.png","sizes":"512x512"}
    ]}"#,
    );
    assert_eq!(icons.len(), 3);
    assert_eq!(icons[0], (false, 192, base.join("icon.png").unwrap()));
    assert_eq!(icons[1], (true, 48, base.join("../logo.svg").unwrap()));
    assert_eq!(
        icons[2],
        (
            false,
            512,
            Url::parse("https://example.org/cdn.png").unwrap()
        )
    );
}

fn page_icons(requests: &IconRequests<'_>, page: &Url) -> (Vec<(bool, u32, Url)>, Option<Url>) {
    let Some((document, bytes)) = requests.fetch(page, 256 << 10, "document") else {
        return (Vec::new(), None);
    };
    let text = String::from_utf8_lossy(&bytes);
    let head = silentfox::html_scan::head_slice(&text);
    let base = silentfox::html_scan::iter_tags(head, "base")
        .into_iter()
        .find_map(|tag| silentfox::html_scan::attr_value(tag, "href"))
        .and_then(|href| document.join(&href).ok())
        .filter(resource_url)
        .unwrap_or(document);
    let mut candidates = Vec::new();
    let mut manifest = None;
    for tag in silentfox::html_scan::iter_tags(head, "link") {
        let Some(rel) = silentfox::html_scan::attr_value(tag, "rel") else {
            continue;
        };
        let Some(href) = silentfox::html_scan::attr_value(tag, "href") else {
            continue;
        };
        let rel_tokens: Vec<String> = rel
            .split_whitespace()
            .map(|r| r.to_ascii_lowercase())
            .collect();
        if manifest.is_none() && rel_tokens.iter().any(|r| r == "manifest") {
            manifest = base.join(&href).ok();
        }
        let touch = rel_tokens.iter().any(|r| r.starts_with("apple-touch-icon"));
        let is_icon = touch || rel_tokens.iter().any(|r| r == "icon");
        if is_icon && candidates.len() < 32 {
            let kind = silentfox::html_scan::attr_value(tag, "type");
            let sizes = silentfox::html_scan::attr_value(tag, "sizes");
            if let Some(c) = icon_candidate(
                &base,
                &href,
                kind.as_deref(),
                sizes.as_deref(),
                if touch { 180 } else { 48 },
            ) {
                candidates.push(c);
            }
        }
    }
    (candidates, manifest)
}

fn upgrade_icon(
    requests: &IconRequests<'_>,
    mut candidates: Vec<(bool, u32, Url)>,
    best: &mut Option<RgbaImage>,
    visited: &mut std::collections::HashSet<Url>,
) {
    candidates.sort_by_key(|(vector, size, _)| std::cmp::Reverse((*vector, *size)));
    for (vector, _, url) in candidates
        .into_iter()
        .filter(|(_, _, url)| visited.insert(url.clone()))
        .take(4)
    {
        let Some((_, bytes)) = requests.fetch(&url, 512 << 10, "image") else {
            continue;
        };
        let raster = || {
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
        let svg = || crate::theme_artwork::svg_icon(&bytes, ICON_SIDE);
        let image = if vector {
            svg().or_else(raster)
        } else {
            raster().or_else(svg)
        };
        let Some(image) = image else { continue };
        let side = image.width().min(image.height());
        if best
            .as_ref()
            .is_none_or(|old| side > old.width().min(old.height()))
        {
            *best = Some(image);
            if side >= ICON_SIDE {
                break;
            }
        }
    }
}

fn file_fresh(path: &Path, max_age: Duration) -> bool {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < max_age)
}

fn favicon(
    agent: &ureq::Agent,
    public: Option<&ureq::Agent>,
    page: &Url,
    addons: &Addons,
) -> Option<Bitmap> {
    let site = origin(page.as_str())?;
    let folder = profile_dir("silentfox-favicons").ok()?;
    let key = silentfox::sha256_hex(site.as_str().as_bytes());
    let high_key = format!("{key}-{ICON_SIDE}");
    let high_path = folder.join(format!("{high_key}.png"));
    let miss_path = folder.join(format!("{high_key}.miss"));
    let cached = |name: &str| {
        let bytes = fs::read(folder.join(format!("{name}.png"))).ok()?;
        decode(&bytes, ICON_SIDE, 256 << 10).map(|image| image.into_rgba8())
    };
    let mut best = cached(&high_key).or_else(|| cached(&key));
    let large = |icon: &Option<RgbaImage>| {
        icon.as_ref()
            .is_some_and(|image| image.width().min(image.height()) >= LARGE_ICON)
    };
    if large(&best) {
        return best.map(Bitmap::new);
    }
    if best.is_some() && file_fresh(&high_path, Duration::from_secs(7 * 86_400)) {
        return best.map(Bitmap::new);
    }
    if best.is_none() && file_fresh(&miss_path, Duration::from_secs(86_400)) {
        return None;
    }

    let requests = IconRequests {
        same_origin: agent,
        public,
        site: &site,
        addons,
    };
    let mut visited = std::collections::HashSet::new();
    for document in std::iter::once(page).chain((page != &site).then_some(&site)) {
        let (candidates, manifest) = page_icons(&requests, document);
        upgrade_icon(&requests, candidates, &mut best, &mut visited);
        if !large(&best) {
            if let Some((location, bytes)) = manifest
                .as_ref()
                .and_then(|url| requests.fetch(url, 128 << 10, "other"))
            {
                upgrade_icon(
                    &requests,
                    manifest_icons(&location, &bytes),
                    &mut best,
                    &mut visited,
                );
            }
        }
        if large(&best) {
            break;
        }
    }
    if !large(&best) {
        let defaults = ["/apple-touch-icon.png", "/favicon.ico"]
            .into_iter()
            .filter_map(|path| icon_candidate(&site, path, None, None, 0))
            .collect();
        upgrade_icon(&requests, defaults, &mut best, &mut visited);
    }
    match best {
        Some(image) => {
            let side = image.width().min(image.height());
            if cached(&high_key).is_none_or(|old| old.width().min(old.height()) <= side) {
                cache_image(&image, &folder, &high_key);
            }
            let _ = fs::remove_file(&miss_path);
            Some(Bitmap::new(image))
        }
        None => {
            if fs::create_dir_all(&folder).is_ok() {
                let _ = fs::write(&miss_path, b"");
            }
            None
        }
    }
}

fn public_icon_client() -> Option<ureq::Agent> {
    // This resolver checks the destination's socket address on a direct connection.
    // A proxied request can't make that check, so keep these fetches same-origin.
    if silentfox::proxy::enabled() {
        return None;
    }
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(3)))
        .build();
    Some(ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::default(),
        PublicIconResolver,
    ))
}

fn client(seconds: u64) -> ureq::Agent {
    silentfox::proxy::https_client(seconds, true)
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
    Icon(Url, Option<Bitmap>),
    BookmarkTitle(crate::bookmarks::Bookmark, String),
    Places(Result<Vec<Location>, String>),
    Forecast(Location, Result<Reading, String>),
}

#[derive(Default)]
struct SiteIcon {
    loading: Option<Url>,
    bitmap: Option<Rc<Bitmap>>,
}

pub struct PageData {
    icons: RefCell<HashMap<String, SiteIcon>>,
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
            let agent = client(4);
            let requests = IconRequests {
                same_origin: &agent,
                public: None,
                site: &url,
                addons: &addons,
            };
            let Some((_, bytes)) = requests.fetch(&url, 256 << 10, "document") else {
                return;
            };
            let text = String::from_utf8_lossy(&bytes);
            if let Some(title) = silentfox::html_scan::extract_title(&text) {
                if tx.send(Event::BookmarkTitle(mark, title)).is_ok() {
                    notice.notice();
                }
            }
        });
    }
    pub fn load_icons<'a>(
        &self,
        shortcuts: impl IntoIterator<Item = &'a str>,
        bookmarks: impl IntoIterator<Item = &'a str>,
        addons: &Addons,
        notice: nwg::NoticeSender,
    ) {
        let mut icons = self.icons.borrow_mut();
        let mut urls = Vec::new();
        for page in shortcuts
            .into_iter()
            .filter_map(icon_page)
            .chain(bookmarks.into_iter().filter_map(origin))
            .take(48)
        {
            let Some(site) = origin(page.as_str()) else {
                continue;
            };
            if let std::collections::hash_map::Entry::Vacant(entry) = icons.entry(site.to_string())
            {
                entry.insert(SiteIcon {
                    loading: Some(page.clone()),
                    bitmap: None,
                });
                urls.push(page);
            }
        }
        drop(icons);
        self.fetch_icons(urls, addons, notice);
    }
    pub fn refresh_shortcut_icon(&self, site: &str, addons: &Addons, notice: nwg::NoticeSender) {
        let Some(page) = icon_page(site) else { return };
        let Some(url) = origin(site) else { return };
        let mut icons = self.icons.borrow_mut();
        let icon = icons.entry(url.to_string()).or_default();
        if icon.loading.as_ref() == Some(&page)
            || icon
                .bitmap
                .as_ref()
                .is_some_and(|bitmap| bitmap.width.min(bitmap.height) >= LARGE_ICON as i32)
        {
            return;
        }
        icon.loading = Some(page.clone());
        drop(icons);
        self.fetch_icons(vec![page], addons, notice);
    }
    fn fetch_icons(&self, urls: Vec<Url>, addons: &Addons, notice: nwg::NoticeSender) {
        if urls.is_empty() {
            return;
        }
        let workers = urls.len().min(4);
        let queue = std::sync::Arc::new(std::sync::Mutex::new(
            std::collections::VecDeque::from(urls),
        ));
        for _ in 0..workers {
            let queue = std::sync::Arc::clone(&queue);
            let addons = addons.clone();
            let tx = self.tx.clone();
            let notice = notice.clone();
            std::thread::spawn(move || {
                let agent = client(2);
                let public = public_icon_client();
                loop {
                    let page = {
                        let Ok(mut guard) = queue.lock() else {
                            break;
                        };
                        guard.pop_front()
                    };
                    let Some(page) = page else {
                        break;
                    };
                    let icon = favicon(&agent, public.as_ref(), &page, &addons);
                    if tx.send(Event::Icon(page, icon)).is_err() {
                        break;
                    }
                    notice.notice();
                }
            });
        }
    }
    pub fn store_icon(&self, page: Url, bitmap: Option<Bitmap>) {
        let Some(site) = origin(page.as_str()) else {
            return;
        };
        let mut stored = self.icons.borrow_mut();
        let icon = stored.entry(site.to_string()).or_default();
        if icon.loading.as_ref() == Some(&page) {
            icon.loading = None;
        }
        if let Some(bitmap) = bitmap {
            let side = bitmap.width.min(bitmap.height);
            if icon
                .bitmap
                .as_ref()
                .is_none_or(|current| side > current.width.min(current.height))
            {
                icon.bitmap = Some(Rc::new(bitmap));
            }
        }
    }
    pub fn with_icon(&self, url: &str, draw: impl FnOnce(Option<&Bitmap>)) {
        draw(self.cached_icon(url).as_deref());
    }
    pub fn cached_icon(&self, url: &str) -> Option<Rc<Bitmap>> {
        let origin = origin(url)?;
        self.icons.borrow().get(origin.as_str())?.bitmap.clone()
    }
    pub fn remember_icon(&self, url: &Url, bitmap: Rc<Bitmap>) {
        let Some(site) = origin(url.as_str()) else {
            return;
        };
        let mut stored = self.icons.borrow_mut();
        let icon = stored.entry(site.to_string()).or_default();
        let side = bitmap.width.min(bitmap.height);
        if icon
            .bitmap
            .as_ref()
            .is_none_or(|current| side >= current.width.min(current.height))
        {
            icon.bitmap = Some(bitmap);
        }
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
