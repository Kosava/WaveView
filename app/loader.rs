//! Dekodiranje slika, EXIF, SVG, animirani GIF, sličice (thumbnails).
//! Nema zavisnosti od UI-ja, pa se sve izvršava i u pozadinskim thread-ovima.

use anyhow::{anyhow, Context, Result};
use image::{AnimationDecoder, DynamicImage, RgbaImage};
use std::cmp::Ordering;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "webp", "bmp", "gif", "tif", "tiff", "ico", "tga", "qoi", "pbm",
    "pgm", "ppm", "pnm", "hdr", "exr", "svg",
];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Clone)]
pub struct Frame {
    pub image: Arc<RgbaImage>,
    pub delay: Duration,
}

pub struct Decoded {
    pub image: Arc<RgbaImage>,
    /// Popunjeno samo za animirane GIF-ove (više od jednog frejma).
    pub frames: Vec<Frame>,
    pub exif: Vec<(String, String)>,
    pub file_size: u64,
    pub format: String,
}

pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub fn load(path: &Path) -> Result<Decoded> {
    let file_size = std::fs::metadata(path)
        .with_context(|| format!("Ne mogu da pročitam {}", path.display()))?
        .len();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "svg" {
        let img = load_svg(path)?;
        return Ok(Decoded {
            image: Arc::new(img),
            frames: Vec::new(),
            exif: Vec::new(),
            file_size,
            format: "SVG".into(),
        });
    }

    let (exif, orientation) = read_exif(path);

    if ext == "gif" {
        if let Ok(file) = File::open(path) {
            if let Ok(dec) = image::codecs::gif::GifDecoder::new(BufReader::new(file)) {
                if let Ok(frames) = dec.into_frames().collect_frames() {
                    if frames.len() > 1 {
                        let frames: Vec<Frame> = frames
                            .into_iter()
                            .map(|f| {
                                let (n, d) = f.delay().numer_denom_ms();
                                let ms = if d == 0 { 100 } else { n / d };
                                // Kao i pregledači: ekstremno kratki delay → 100 ms.
                                let ms = if ms < 20 { 100 } else { ms };
                                Frame {
                                    image: Arc::new(f.into_buffer()),
                                    delay: Duration::from_millis(ms as u64),
                                }
                            })
                            .collect();
                        return Ok(Decoded {
                            image: frames[0].image.clone(),
                            frames,
                            exif,
                            file_size,
                            format: "GIF (animiran)".into(),
                        });
                    }
                }
            }
        }
    }

    let reader = image::ImageReader::open(path)
        .with_context(|| format!("Ne mogu da otvorim {}", path.display()))?
        .with_guessed_format()?;
    let format = reader
        .format()
        .map(|f| format!("{f:?}").to_uppercase())
        .unwrap_or_else(|| ext.to_uppercase());
    let mut img = reader
        .decode()
        .with_context(|| format!("Ne mogu da dekodiram {}", path.display()))?;

    if let Some(o) = orientation.and_then(|o| image::metadata::Orientation::from_exif(o as u8)) {
        img.apply_orientation(o);
    }

    Ok(Decoded {
        image: Arc::new(to_rgba8(img)),
        frames: Vec::new(),
        exif,
        file_size,
        format,
    })
}

/// HDR/EXR su linearni float — jednostavan clamp + gama da bi izgledali ispravno.
fn to_rgba8(img: DynamicImage) -> RgbaImage {
    match img {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            let f = img.to_rgba32f();
            let (w, h) = f.dimensions();
            let mut out = RgbaImage::new(w, h);
            let enc = |c: f32| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
            for (x, y, p) in f.enumerate_pixels() {
                out.put_pixel(x, y, image::Rgba([enc(p[0]), enc(p[1]), enc(p[2]), (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8]));
            }
            out
        }
        other => other.to_rgba8(),
    }
}

fn load_svg(path: &Path) -> Result<RgbaImage> {
    use resvg::{tiny_skia, usvg};
    let data = std::fs::read(path)?;
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default())
        .map_err(|e| anyhow!("SVG greška: {e}"))?;
    let size = tree.size();
    let (w, h) = (size.width().max(1.0), size.height().max(1.0));
    let longest = w.max(h);
    // Vektor renderujemo dovoljno oštro, ali bez ludih dimenzija.
    let scale = if longest < 1024.0 {
        1024.0 / longest
    } else if longest > 4096.0 {
        4096.0 / longest
    } else {
        1.0
    };
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| anyhow!("SVG je prevelik"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());

    // tiny-skia daje premultiplied alfa; Slint/image očekuju straight.
    let mut buf = pixmap.take();
    for px in buf.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(pw, ph, buf).ok_or_else(|| anyhow!("Neispravan SVG bafer"))
}

/// Vraća (lista EXIF polja, EXIF orijentacija).
fn read_exif(path: &Path) -> (Vec<(String, String)>, Option<u32>) {
    let Ok(file) = File::open(path) else {
        return (Vec::new(), None);
    };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else {
        return (Vec::new(), None);
    };
    let orientation = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0));
    let rows = exif
        .fields()
        .filter(|f| f.ifd_num == exif::In::PRIMARY)
        .map(|f| {
            (
                f.tag.to_string(),
                f.display_value().with_unit(&exif).to_string(),
            )
        })
        .filter(|(_, v)| !v.is_empty() && v.len() < 200)
        .collect();
    (rows, orientation)
}

pub fn make_thumbnail(path: &Path, size: u32) -> Option<Thumb> {
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("svg"))
        .unwrap_or(false);
    let rgba = if is_svg {
        let img = load_svg(path).ok()?;
        DynamicImage::ImageRgba8(img).thumbnail(size, size).to_rgba8()
    } else {
        let img = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?;
        to_rgba8(img.thumbnail(size, size))
    };
    Some(Thumb {
        width: rgba.width(),
        height: rgba.height(),
        data: rgba.into_raw(),
    })
}

/// Podržane slike iz foldera, prirodno sortirane (img2 < img10).
pub fn collect_images_from_dir(dir: &Path) -> Vec<PathBuf> {
    let mut images: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_supported(p))
        .collect();
    images.sort_by(|a, b| {
        natural_cmp(
            &a.file_name().unwrap_or_default().to_string_lossy(),
            &b.file_name().unwrap_or_default().to_string_lossy(),
        )
    });
    images
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na = String::new();
                let mut nb = String::new();
                while let Some(&c) = a.peek() {
                    if c.is_ascii_digit() {
                        na.push(c);
                        a.next();
                    } else {
                        break;
                    }
                }
                while let Some(&c) = b.peek() {
                    if c.is_ascii_digit() {
                        nb.push(c);
                        b.next();
                    } else {
                        break;
                    }
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                let ord = ca.to_lowercase().cmp(cb.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("iv-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn natural_sort() {
        let mut v = vec!["img10.png", "img2.png", "IMG1.png", "img02.png"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["IMG1.png", "img2.png", "img02.png", "img10.png"]);
    }

    #[test]
    fn loads_png() {
        let p = tmp("a.png");
        RgbaImage::from_pixel(7, 5, Rgba([10, 20, 30, 255])).save(&p).unwrap();
        let d = load(&p).unwrap();
        assert_eq!((d.image.width(), d.image.height()), (7, 5));
        assert!(d.frames.is_empty());
        assert_eq!(d.format, "PNG");
    }

    #[test]
    fn loads_svg_with_alpha() {
        let p = tmp("a.svg");
        std::fs::write(
            &p,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let d = load(&p).unwrap();
        // skalirano na ≥1024 duže strane, proporcije očuvane
        assert_eq!(d.image.width(), 1024);
        assert_eq!(d.image.height(), 512);
        assert_eq!(d.image.get_pixel(10, 10).0, [255, 0, 0, 255]);
    }

    #[test]
    fn loads_animated_gif() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};
        let p = tmp("anim.gif");
        {
            let f = std::fs::File::create(&p).unwrap();
            let mut enc = GifEncoder::new(f);
            for c in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                let img = RgbaImage::from_pixel(4, 4, Rgba(c));
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(80, 1)))
                    .unwrap();
            }
        }
        let d = load(&p).unwrap();
        assert_eq!(d.frames.len(), 3);
        assert_eq!(d.frames[0].delay, Duration::from_millis(80));
    }

    #[test]
    fn collects_only_supported() {
        let dir = tmp("dir").with_extension("d");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["b10.png", "b2.PNG", "notes.txt", "c.svg"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let names: Vec<String> = collect_images_from_dir(&dir)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["b2.PNG", "b10.png", "c.svg"]);
    }

    #[test]
    fn thumbnail_fits() {
        let p = tmp("big.png");
        RgbaImage::from_pixel(400, 200, Rgba([1, 2, 3, 255])).save(&p).unwrap();
        let t = make_thumbnail(&p, 128).unwrap();
        assert_eq!((t.width, t.height), (128, 64));
        assert_eq!(t.data.len(), 128 * 64 * 4);
    }
}
