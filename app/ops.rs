//! Operacije nad pikselima: rotacija, flip, prikaz kanala, čuvanje.

use anyhow::{Context, Result};
use image::{imageops, DynamicImage, Rgba, RgbaImage};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    /// Slika kakva jeste (sa alfom)
    Rgba,
    /// Bez alfe
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
}

impl Channel {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Channel::Rgb,
            2 => Channel::Red,
            3 => Channel::Green,
            4 => Channel::Blue,
            5 => Channel::Alpha,
            _ => Channel::Rgba,
        }
    }
}

pub fn apply_channel(img: &RgbaImage, ch: Channel) -> RgbaImage {
    match ch {
        Channel::Rgba => img.clone(),
        Channel::Rgb => {
            let mut out = img.clone();
            for p in out.pixels_mut() {
                p[3] = 255;
            }
            out
        }
        Channel::Red | Channel::Green | Channel::Blue | Channel::Alpha => {
            let idx = match ch {
                Channel::Red => 0,
                Channel::Green => 1,
                Channel::Blue => 2,
                _ => 3,
            };
            let mut out = img.clone();
            for p in out.pixels_mut() {
                let v = p[idx];
                *p = Rgba([v, v, v, 255]);
            }
            out
        }
    }
}

pub fn rotate_cw(img: &RgbaImage) -> RgbaImage {
    imageops::rotate90(img)
}
pub fn rotate_ccw(img: &RgbaImage) -> RgbaImage {
    imageops::rotate270(img)
}
pub fn flip_h(img: &RgbaImage) -> RgbaImage {
    imageops::flip_horizontal(img)
}
pub fn flip_v(img: &RgbaImage) -> RgbaImage {
    imageops::flip_vertical(img)
}

pub fn to_slint(img: &RgbaImage) -> slint::Image {
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    ))
}

pub fn from_raw_rgba(width: u32, height: u32, data: Vec<u8>) -> Option<RgbaImage> {
    RgbaImage::from_raw(width, height, data)
}

/// Čuva sliku; format se bira prema ekstenziji. JPEG/BMP ne podržavaju alfu.
pub fn save_image(img: &RgbaImage, path: &Path) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "bmp" => DynamicImage::ImageRgba8(img.clone()).to_rgb8().save(path),
        _ => img.save(path),
    }
    .with_context(|| format!("Ne mogu da sačuvam {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_swaps_dimensions_and_pixels() {
        let mut img = RgbaImage::new(3, 2);
        img.put_pixel(0, 0, Rgba([9, 0, 0, 255]));
        let r = rotate_cw(&img);
        assert_eq!(r.dimensions(), (2, 3));
        // gornji-levi piksel odlazi u gornji-desni ugao posle rotacije udesno
        assert_eq!(r.get_pixel(1, 0).0, [9, 0, 0, 255]);
        let back = rotate_ccw(&r);
        assert_eq!(back.get_pixel(0, 0).0, [9, 0, 0, 255]);
    }

    #[test]
    fn flips() {
        let mut img = RgbaImage::new(2, 2);
        img.put_pixel(0, 0, Rgba([1, 1, 1, 255]));
        assert_eq!(flip_h(&img).get_pixel(1, 0).0, [1, 1, 1, 255]);
        assert_eq!(flip_v(&img).get_pixel(0, 1).0, [1, 1, 1, 255]);
    }

    #[test]
    fn channel_views() {
        let img = RgbaImage::from_pixel(1, 1, Rgba([10, 20, 30, 40]));
        assert_eq!(apply_channel(&img, Channel::Green).get_pixel(0, 0).0, [20, 20, 20, 255]);
        assert_eq!(apply_channel(&img, Channel::Alpha).get_pixel(0, 0).0, [40, 40, 40, 255]);
        assert_eq!(apply_channel(&img, Channel::Rgb).get_pixel(0, 0).0, [10, 20, 30, 255]);
    }

    #[test]
    fn save_jpeg_drops_alpha_and_roundtrips_png() {
        let dir = std::env::temp_dir().join(format!("iv-ops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = RgbaImage::from_pixel(8, 8, Rgba([200, 100, 50, 128]));
        save_image(&img, &dir.join("a.jpg")).unwrap();
        save_image(&img, &dir.join("a.png")).unwrap();
        assert_eq!(image::open(dir.join("a.png")).unwrap().to_rgba8().get_pixel(0, 0).0, [200, 100, 50, 128]);
        assert!(image::open(dir.join("a.jpg")).is_ok());
    }
}
