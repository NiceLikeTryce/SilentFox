use crate::{destination, extensions::Addons};
use image::{ImageFormat, ImageReader};
use scraper::ElementRef;
use std::{
    io::Cursor,
    time::{Duration, Instant},
};
use url::Url;

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
impl Picture {
    pub fn size(&self, available: i32) -> (i32, i32) {
        let w = (self.width as i32).min(available.max(1));
        (w, (w * self.height as i32 / self.width as i32).max(1))
    }
}
fn decode(bytes: &[u8], format: ImageFormat, bg: u32, hint: u32) -> Option<Picture> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 << 20);
    reader.limits(limits);
    let raster = reader.decode().ok()?;
    if raster.width() < 3 || raster.height() < 3 {
        return None;
    }
    let raster = if raster.width() > hint || raster.height() > 600 {
        raster.thumbnail(hint, 600)
    } else {
        raster
    };
    let rgba = raster.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut pixels = rgba.into_raw();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let opacity = pixel[3] as u32;
        for (i, c) in pixel[..3].iter_mut().enumerate() {
            *c = ((*c as u32 * opacity + ((bg >> (8 * i)) & 255) * (255 - opacity)) / 255) as u8;
        }
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Some(Picture {
        width,
        height,
        pixels,
    })
}
pub struct Pictures<'a> {
    pub agent: Option<&'a ureq::Agent>,
    remaining: usize,
    deadline: Option<Instant>,
}
impl<'a> Pictures<'a> {
    pub fn new(agent: Option<&'a ureq::Agent>) -> Self {
        Self {
            agent,
            remaining: 4,
            deadline: None,
        }
    }
    pub fn load(
        &mut self,
        el: ElementRef<'_>,
        base: &Url,
        origin: &Url,
        addons: &Addons,
        bg: u32,
    ) -> Option<Picture> {
        let agent = self.agent?;
        let url = destination(el.attr("src")?, Some(base)).ok()?;
        if self.remaining == 0
            || url.origin() != origin.origin()
            || url.path().to_ascii_lowercase().ends_with(".svg")
            || addons.host_blocked(&url)
            || addons.network_blocked(&url, origin, "image")
        {
            return None;
        }
        let width = el
            .attr("width")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(800);
        let height = el
            .attr("height")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(600);
        if width < 3 || height < 3 {
            return None;
        }
        let deadline = *self
            .deadline
            .get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
        let left = deadline.checked_duration_since(Instant::now())?;
        self.remaining -= 1;
        let mut res = agent
            .get(&url[..url::Position::AfterQuery])
            .header("Accept", "image/png,image/jpeg,image/webp")
            .config()
            .timeout_global(Some(left))
            .build()
            .call()
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let mime = res
            .headers()
            .get("content-type")?
            .to_str()
            .ok()?
            .split(';')
            .next()?
            .trim();
        let format = match mime {
            "image/png" => ImageFormat::Png,
            "image/jpeg" => ImageFormat::Jpeg,
            "image/webp" => ImageFormat::WebP,
            _ => return None,
        };
        let bytes = res
            .body_mut()
            .with_config()
            .limit(2 << 20)
            .read_to_vec()
            .ok()?;
        decode(&bytes, format, bg, width.min(800))
    }
}
