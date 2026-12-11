//! Fit an image to what a platform accepts, keeping the stored original: the platform gets a
//! JPEG, within an aspect-ratio range, at a size it takes.
//!
//! Instagram takes JPEG only, from 4:5 to 1.91:1, up to 8 MB and 1440 px wide. A person's design
//! is often 3:4, a PNG or a screenshot. With `fit_images` set on an Instagram target, the
//! scheduler calls [`prepare`] just before publishing: each image the platform would refuse is
//! decoded, padded or cropped to the nearest accepted ratio, scaled down and encoded as JPEG, and
//! stored as its own media file. The original stays as it was, so other targets of the same post
//! still publish it untouched, and an image the platform already takes is passed through as is.
//!
//! The work is deterministic: the same file and settings give the same bytes, so the stored
//! result is reused (media is stored once under its SHA-256) and a retry sees the same media id.

use std::collections::HashMap;
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::connectors::{ConnectorError, MediaFile, TargetContent};
use crate::media::MediaKind;

/// What a platform takes of an image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Narrowest accepted width ÷ height.
    pub min_ratio: f64,
    /// Widest accepted width ÷ height.
    pub max_ratio: f64,
    /// Widest image the platform keeps; wider ones are scaled down.
    pub max_width: u32,
    /// Largest file, in bytes.
    pub max_bytes: u64,
    /// The only type taken.
    pub mime: &'static str,
}

/// Instagram's image specification (IG User Media, "Image Specifications").
pub const INSTAGRAM: Limits = Limits {
    min_ratio: 0.8,
    max_ratio: 1.91,
    max_width: 1440,
    max_bytes: 8 * 1024 * 1024,
    mime: "image/jpeg",
};

/// The widest image Sendcast will decode: a decoded image takes four bytes a pixel in memory.
const MAX_PIXELS: u64 = 64_000_000;
const JPEG_QUALITY: u8 = 90;
/// The same tolerance the ratio check uses.
pub const RATIO_SLACK: f64 = 1e-3;

/// What to do with an image outside the accepted ratios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FitImages {
    /// Leave images alone: one outside the ratios, or not a JPEG, is refused (the default).
    Off,
    /// Add bands of the background colour on the short sides, so the whole image stays visible.
    Pad,
    /// Cut the long side from both ends, so the image fills the frame.
    Crop,
}

/// The colour of the bands added by [`FitImages::Pad`], and behind transparent areas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Background {
    White,
    Black,
    /// The average colour of the image's own edge.
    Auto,
    Rgb([u8; 3]),
}

impl Background {
    /// `white`, `black`, `auto` or `#rrggbb`.
    pub fn parse(s: &str) -> Option<Background> {
        match s.trim().to_ascii_lowercase().as_str() {
            "white" => Some(Background::White),
            "black" => Some(Background::Black),
            "auto" => Some(Background::Auto),
            hex => {
                let h = hex.strip_prefix('#')?;
                if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let n = u32::from_str_radix(h, 16).ok()?;
                Some(Background::Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8]))
            }
        }
    }
}

/// What a target asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Plan {
    pub fit: FitImages,
    pub background: Background,
}

impl Plan {
    /// The plan of a target's options, `None` when it asks for no fitting.
    pub fn from_options(fit: Option<FitImages>, background: Option<&str>) -> Option<Plan> {
        let fit = fit.filter(|f| *f != FitImages::Off)?;
        Some(Plan { fit, background: background.and_then(Background::parse).unwrap_or(Background::White) })
    }
}

/// Whether the platform takes the file as it is.
pub fn taken_as_is(l: &Limits, mime: &str, size: u64, width: Option<u32>, height: Option<u32>) -> bool {
    mime == l.mime && size <= l.max_bytes && ratio_ok(l, width, height)
}

/// Whether the ratio is accepted; an unknown size passes.
pub fn ratio_ok(l: &Limits, width: Option<u32>, height: Option<u32>) -> bool {
    match (width, height) {
        (Some(w), Some(h)) if h > 0 => {
            let r = w as f64 / h as f64;
            (l.min_ratio - RATIO_SLACK..=l.max_ratio + RATIO_SLACK).contains(&r)
        }
        _ => true,
    }
}

/// The result of fitting: where the picture lands on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Part of the source kept: x, y, width, height.
    pub crop: (u32, u32, u32, u32),
    /// Size the kept part is scaled to.
    pub scaled: (u32, u32),
    /// Size of the finished image.
    pub canvas: (u32, u32),
}

/// Work out the crop, scale and canvas for a `w`×`h` source. Pure arithmetic, so it is tested on
/// its own.
pub fn geometry(l: &Limits, w: u32, h: u32, fit: FitImages) -> Geometry {
    let r = w as f64 / h as f64;
    let mut crop = (0, 0, w, h);
    let mut pad = false;
    if r < l.min_ratio - RATIO_SLACK || r > l.max_ratio + RATIO_SLACK {
        match fit {
            FitImages::Crop if r < l.min_ratio => {
                let kept = ((w as f64 / l.min_ratio).floor() as u32).max(1);
                crop = (0, (h - kept) / 2, w, kept);
            }
            FitImages::Crop => {
                let kept = ((h as f64 * l.max_ratio).floor() as u32).max(1);
                crop = (w.saturating_sub(kept) / 2, 0, kept.min(w), h);
            }
            _ => pad = true,
        }
    }
    let (cw, ch) = (crop.2, crop.3);
    // Scale so the finished image is at most `max_width` wide; never up.
    let wide = if pad && r < l.min_ratio { (ch as f64 * l.min_ratio).ceil() } else { cw as f64 };
    let s = (l.max_width as f64 / wide).min(1.0);
    let scaled = (((cw as f64 * s).round() as u32).max(1), ((ch as f64 * s).round() as u32).max(1));
    let canvas = if pad {
        if r < l.min_ratio {
            (((scaled.1 as f64 * l.min_ratio).ceil() as u32).max(scaled.0), scaled.1)
        } else {
            (scaled.0, ((scaled.0 as f64 / l.max_ratio).ceil() as u32).max(scaled.1))
        }
    } else {
        // Rounding the scaled sides can move the ratio a hair outside the range: keep it inside.
        let (sw, sh) = scaled;
        let q = sw as f64 / sh as f64;
        if q < l.min_ratio {
            (sw, ((sw as f64 / l.min_ratio).floor() as u32).max(1))
        } else if q > l.max_ratio {
            (sw, ((sw as f64 / l.max_ratio).ceil() as u32).max(1))
        } else {
            scaled
        }
    };
    let scaled = if pad { scaled } else { canvas };
    Geometry { crop, scaled, canvas }
}

/// Decode `src`, fit it as `plan` says and write a JPEG to `dst`. Returns the written size.
/// Blocking: call it from `spawn_blocking`.
pub fn fit_file(l: &Limits, src: &Path, dst: &Path, plan: Plan) -> Result<(u32, u32), String> {
    let reader = ImageReader::open(src)
        .map_err(|e| format!("cannot read the file: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("cannot read the file: {e}"))?;
    let mut decoder = reader.into_decoder().map_err(|e| format!("cannot decode the image: {e}"))?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w as u64 * h as u64 > MAX_PIXELS {
        return Err(format!(
            "the image is {w}×{h}; Sendcast prepares images up to {} million pixels",
            MAX_PIXELS / 1_000_000
        ));
    }
    let orientation = decoder.orientation().map_err(|e| format!("cannot decode the image: {e}"))?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| format!("cannot decode the image: {e}"))?;
    img.apply_orientation(orientation);
    let (w, h) = (img.width(), img.height());
    let g = geometry(l, w, h, plan.fit);

    // JPEG has no transparency: flatten it onto the background colour, so transparent areas show
    // the colour that was chosen rather than black. `auto` takes the edge colour of the result.
    let base = match plan.background {
        Background::Black => [0, 0, 0],
        Background::Rgb(c) => c,
        Background::White | Background::Auto => [255, 255, 255],
    };
    let rgb = if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        drop(img);
        let mut flat = RgbImage::new(w, h);
        for (x, y, p) in rgba.enumerate_pixels() {
            flat.put_pixel(x, y, Rgb(over(p.0, base)));
        }
        flat
    } else {
        img.into_rgb8()
    };
    let bg = if plan.background == Background::Auto { edge_colour(&rgb) } else { base };

    // Copy only when something is cut: a decoded photo is tens of megabytes.
    let kept = if g.crop == (0, 0, w, h) {
        rgb
    } else {
        let part = imageops::crop_imm(&rgb, g.crop.0, g.crop.1, g.crop.2, g.crop.3).to_image();
        drop(rgb);
        part
    };
    let scaled = if (kept.width(), kept.height()) == g.scaled {
        kept
    } else {
        imageops::resize(&kept, g.scaled.0, g.scaled.1, FilterType::Lanczos3)
    };
    let mut canvas = RgbImage::from_pixel(g.canvas.0, g.canvas.1, Rgb(bg));
    let x = (g.canvas.0 - scaled.width()) / 2;
    let y = (g.canvas.1 - scaled.height()) / 2;
    imageops::replace(&mut canvas, &scaled, x as i64, y as i64);

    let file = std::fs::File::create(dst).map_err(|e| format!("cannot write the file: {e}"))?;
    let mut out = std::io::BufWriter::new(file);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&canvas)
        .map_err(|e| format!("cannot encode the image: {e}"))?;
    std::io::Write::flush(&mut out).map_err(|e| format!("cannot write the file: {e}"))?;
    Ok(g.canvas)
}

/// A pixel with transparency over a solid colour.
fn over(p: [u8; 4], bg: [u8; 3]) -> [u8; 3] {
    let a = p[3] as u32;
    let mix = |c: u8, b: u8| ((c as u32 * a + b as u32 * (255 - a) + 127) / 255) as u8;
    [mix(p[0], bg[0]), mix(p[1], bg[1]), mix(p[2], bg[2])]
}

/// The average colour of the outermost rows and columns.
fn edge_colour(img: &RgbImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    let mut add = |x: u32, y: u32| {
        for (s, c) in sum.iter_mut().zip(img.get_pixel(x, y).0) {
            *s += c as u64;
        }
        n += 1;
    };
    for x in 0..w {
        add(x, 0);
        add(x, h - 1);
    }
    for y in 1..h.saturating_sub(1) {
        add(0, y);
        add(w - 1, y);
    }
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

/// The file name of a prepared copy: `design.png` → `design-fitted.jpg`.
fn prepared_name(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    format!("{stem}-fitted.jpg")
}

/// Replace each image of `content` the platform would refuse with its fitted copy.
///
/// Images taken as they are, other media kinds and other parts are untouched. A copy is made once
/// per source file and plan and kept for later polls of the same target.
pub async fn prepare(
    app: &App,
    limits: &Limits,
    plan: Plan,
    mut content: TargetContent,
) -> Result<TargetContent, ConnectorError> {
    for part in &mut content.parts {
        for m in &mut part.media {
            if m.kind != MediaKind::Image || taken_as_is(limits, &m.mime, m.size, m.width, m.height) {
                continue;
            }
            *m = fitted_copy(app, limits, plan, m).await?;
        }
    }
    Ok(content)
}

async fn fitted_copy(
    app: &App,
    limits: &Limits,
    plan: Plan,
    m: &MediaFile,
) -> Result<MediaFile, ConnectorError> {
    let key = format!("{}|{:?}", m.id, plan);
    if let Some(done) = app.fitted.lock().unwrap().get(&key).cloned() {
        return Ok(MediaFile { alt: m.alt.clone(), ..done });
    }
    let fail =
        |why: String| ConnectorError::invalid(format!("could not prepare {} for Instagram: {why}", m.name));
    let src = m.path.clone().ok_or_else(|| fail("the file is no longer stored".into()))?;
    let dir = app.media.dir().join("tmp");
    tokio::fs::create_dir_all(&dir).await.map_err(|e| fail(e.to_string()))?;
    let work = dir.join(crate::new_id("fit"));
    tokio::fs::create_dir_all(&work).await.map_err(|e| fail(e.to_string()))?;
    let dst = work.join(prepared_name(&m.name));
    let limits = *limits;
    let (from, to) = (src, dst.clone());
    let _one_at_a_time = app.fitting.lock().await;
    let done = tokio::task::spawn_blocking(move || fit_file(&limits, &from, &to, plan))
        .await
        .map_err(|e| fail(e.to_string()))?;
    let stored = match done {
        Ok(_) => app.media.ingest_path(&app.store, &dst).await.map_err(|e| fail(e.to_string())),
        Err(why) => Err(fail(why)),
    };
    let _ = tokio::fs::remove_dir_all(&work).await;
    let rec = stored?;
    let path = app.media.file_of(&app.store, &rec.id).ok().flatten().map(|(p, _)| p);
    let file = MediaFile {
        id: rec.id,
        name: rec.name,
        kind: rec.kind,
        mime: rec.mime,
        size: rec.size,
        width: rec.width,
        height: rec.height,
        duration_ms: None,
        alt: m.alt.clone(),
        path,
    };
    let mut cache = app.fitted.lock().unwrap();
    if cache.len() > 64 {
        cache.clear();
    }
    cache.insert(key, file.clone());
    Ok(file)
}

/// Prepared copies made by this process, by source file and plan.
pub type Fitted = std::sync::Mutex<HashMap<String, MediaFile>>;

#[cfg(test)]
mod tests {
    use super::*;

    const L: Limits = INSTAGRAM;

    fn ratio(g: &Geometry) -> f64 {
        g.canvas.0 as f64 / g.canvas.1 as f64
    }

    fn accepted(r: f64) -> bool {
        (L.min_ratio - RATIO_SLACK..=L.max_ratio + RATIO_SLACK).contains(&r)
    }

    #[test]
    fn a_3_by_4_design_is_padded_to_4_by_5_with_nothing_cut() {
        let g = geometry(&L, 3504, 4672, FitImages::Pad);
        assert_eq!(g.crop, (0, 0, 3504, 4672), "the whole picture is kept");
        assert!(g.canvas.0 <= 1441 && accepted(ratio(&g)), "{g:?}");
        assert!(g.scaled.0 <= g.canvas.0 && g.scaled.1 == g.canvas.1, "bands on the sides only: {g:?}");
    }

    #[test]
    fn a_3_by_4_design_is_cropped_to_4_by_5_from_top_and_bottom() {
        let g = geometry(&L, 3000, 4000, FitImages::Crop);
        assert_eq!(g.crop, (0, 125, 3000, 3750), "3000 ÷ 0.8 = 3750 rows kept, 125 cut at each end");
        assert_eq!(g.canvas, g.scaled);
        assert!(accepted(ratio(&g)), "{g:?}");
    }

    #[test]
    fn a_banner_wider_than_1_91_is_padded_above_and_below_or_cropped_at_the_sides() {
        let pad = geometry(&L, 3000, 1000, FitImages::Pad);
        assert_eq!(pad.crop, (0, 0, 3000, 1000));
        assert!(accepted(ratio(&pad)) && pad.scaled.0 == pad.canvas.0, "{pad:?}");
        let crop = geometry(&L, 3000, 1000, FitImages::Crop);
        assert_eq!(crop.crop.1, 0);
        assert!(crop.crop.2 < 3000 && accepted(ratio(&crop)), "{crop:?}");
    }

    #[test]
    fn an_image_in_range_keeps_its_ratio_and_is_only_scaled_down() {
        let g = geometry(&L, 2880, 2880, FitImages::Pad);
        assert_eq!((g.crop, g.canvas), ((0, 0, 2880, 2880), (1440, 1440)));
        let small = geometry(&L, 1080, 1350, FitImages::Crop);
        assert_eq!(small.canvas, (1080, 1350), "never scaled up");
    }

    #[test]
    fn every_size_ends_inside_the_accepted_range_in_both_modes() {
        let sizes = [1, 2, 3, 7, 100, 799, 800, 801, 1079, 1080, 1439, 1440, 1441, 3504, 4672, 9999];
        for &w in &sizes {
            for &h in &sizes {
                for fit in [FitImages::Pad, FitImages::Crop] {
                    let g = geometry(&L, w, h, fit);
                    assert!(accepted(ratio(&g)), "{w}×{h} {fit:?} → {g:?} is {}", ratio(&g));
                    assert!(g.canvas.0 <= 1441, "{w}×{h} {fit:?} → {g:?}");
                    assert!(g.crop.0 + g.crop.2 <= w && g.crop.1 + g.crop.3 <= h, "{w}×{h} {fit:?} → {g:?}");
                    assert!(g.scaled.0 <= g.canvas.0 && g.scaled.1 <= g.canvas.1, "{w}×{h} {fit:?} → {g:?}");
                }
            }
        }
    }

    #[test]
    fn backgrounds_parse_names_and_hex() {
        assert_eq!(Background::parse("white"), Some(Background::White));
        assert_eq!(Background::parse(" AUTO "), Some(Background::Auto));
        assert_eq!(Background::parse("#0a1B2c"), Some(Background::Rgb([10, 27, 44])));
        for bad in ["", "#fff", "#12345g", "red", "0a1b2c"] {
            assert_eq!(Background::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_a_jpeg_in_range_under_the_size_limit_is_taken_as_is() {
        let ok = |m, s, w, h| taken_as_is(&L, m, s, Some(w), Some(h));
        assert!(ok("image/jpeg", 1000, 1080, 1350));
        assert!(!ok("image/png", 1000, 1080, 1350));
        assert!(!ok("image/jpeg", 9 * 1024 * 1024, 1080, 1350));
        assert!(!ok("image/jpeg", 1000, 3504, 4672));
        assert!(taken_as_is(&L, "image/jpeg", 1000, None, None), "unknown dimensions pass");
    }

    fn write(dir: &Path, name: &str, img: &DynamicImage) -> std::path::PathBuf {
        let p = dir.join(name);
        img.save(&p).unwrap();
        p
    }

    fn solid(w: u32, h: u32, c: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, Rgb(c)))
    }

    fn open(p: &Path) -> RgbImage {
        image::open(p).unwrap().to_rgb8()
    }

    fn near(p: &Rgb<u8>, c: [u8; 3]) -> bool {
        p.0.iter().zip(c).all(|(a, b)| (*a as i32 - b as i32).abs() <= 6)
    }

    #[test]
    fn padding_adds_white_bands_and_keeps_the_picture_in_the_middle() {
        let d = tempfile::tempdir().unwrap();
        let src = write(d.path(), "a.png", &solid(300, 400, [200, 30, 30]));
        let dst = d.path().join("out.jpg");
        let plan = Plan { fit: FitImages::Pad, background: Background::White };
        let (w, h) = fit_file(&L, &src, &dst, plan).unwrap();
        assert_eq!((w, h), (320, 400));
        let out = open(&dst);
        assert_eq!(out.dimensions(), (320, 400));
        assert!(near(out.get_pixel(2, 200), [255, 255, 255]), "left band");
        assert!(near(out.get_pixel(317, 200), [255, 255, 255]), "right band");
        assert!(near(out.get_pixel(160, 200), [200, 30, 30]), "picture");
        assert_eq!(&std::fs::read(&dst).unwrap()[..3], &[0xFF, 0xD8, 0xFF], "a JPEG");
    }

    #[test]
    fn cropping_keeps_the_middle_of_the_picture() {
        let d = tempfile::tempdir().unwrap();
        // 300×400: red top quarter, green middle, blue bottom quarter. 4:5 keeps 375 rows.
        let mut img = RgbImage::from_pixel(300, 400, Rgb([0, 200, 0]));
        for y in 0..100 {
            for x in 0..300 {
                img.put_pixel(x, y, Rgb([200, 0, 0]));
                img.put_pixel(x, 399 - y, Rgb([0, 0, 200]));
            }
        }
        let src = write(d.path(), "a.png", &DynamicImage::ImageRgb8(img));
        let dst = d.path().join("out.jpg");
        let plan = Plan { fit: FitImages::Crop, background: Background::White };
        assert_eq!(fit_file(&L, &src, &dst, plan).unwrap(), (300, 375));
        let out = open(&dst);
        assert!(near(out.get_pixel(150, 5), [200, 0, 0]), "top: 12 rows of red are left");
        assert!(near(out.get_pixel(150, 187), [0, 200, 0]), "middle");
        assert!(near(out.get_pixel(150, 369), [0, 0, 200]), "bottom");
    }

    #[test]
    fn large_images_are_scaled_to_1440_wide() {
        let d = tempfile::tempdir().unwrap();
        let src = write(d.path(), "a.png", &solid(3000, 3000, [10, 120, 200]));
        let dst = d.path().join("out.jpg");
        let plan = Plan { fit: FitImages::Pad, background: Background::White };
        assert_eq!(fit_file(&L, &src, &dst, plan).unwrap(), (1440, 1440));
        assert!(std::fs::metadata(&dst).unwrap().len() < L.max_bytes);
    }

    #[test]
    fn transparency_shows_the_background_and_auto_takes_the_edge_colour() {
        let d = tempfile::tempdir().unwrap();
        let clear =
            DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 0, 0, 0])));
        let src = write(d.path(), "t.png", &clear);
        let dst = d.path().join("out.jpg");
        let plan = Plan { fit: FitImages::Pad, background: Background::Rgb([0, 0, 255]) };
        fit_file(&L, &src, &dst, plan).unwrap();
        assert!(near(open(&dst).get_pixel(100, 50), [0, 0, 255]), "transparent areas take the chosen colour");

        let src = write(d.path(), "e.png", &solid(300, 400, [30, 60, 90]));
        let plan = Plan { fit: FitImages::Pad, background: Background::Auto };
        fit_file(&L, &src, &dst, plan).unwrap();
        let out = open(&dst);
        assert!(near(out.get_pixel(1, 200), [30, 60, 90]), "auto band matches the picture's edge");
    }

    #[test]
    fn a_file_that_is_not_an_image_is_refused_with_a_reason() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("x.jpg");
        std::fs::write(&src, b"\xFF\xD8\xFF not really").unwrap();
        let plan = Plan { fit: FitImages::Pad, background: Background::White };
        let e = fit_file(&L, &src, &d.path().join("o.jpg"), plan).unwrap_err();
        assert!(e.contains("decode"), "{e}");
    }

    #[test]
    fn options_make_a_plan_only_when_fitting_is_asked_for() {
        assert_eq!(Plan::from_options(None, None), None);
        assert_eq!(Plan::from_options(Some(FitImages::Off), Some("black")), None);
        let p = Plan::from_options(Some(FitImages::Crop), Some("#102030")).unwrap();
        assert_eq!((p.fit, p.background), (FitImages::Crop, Background::Rgb([16, 32, 48])));
        assert_eq!(Plan::from_options(Some(FitImages::Pad), None).unwrap().background, Background::White);
    }
}
