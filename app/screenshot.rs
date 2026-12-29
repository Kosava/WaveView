//! Hvatanje ekrana.
//!
//! lximage-qt to radi samo na X11 (QScreen::grabWindow). Ovde:
//!  * Wayland (labwc, sway, Hyprland, river…): wlr-screencopy protokol preko `libwayshot`
//!  * X11: `x11rb` (GetImage nad root prozorom)
//!
//! Region se NE bira preko layer-shell-a nego (kao u lximage-qt) posle hvatanja celog ekrana,
//! u našem prozoru preko celog ekrana – radi identično na svakom kompozitoru.

use anyhow::{anyhow, Result};
use image::RgbaImage;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    FullScreen,
    ActiveWindow,
}

#[derive(Clone, Copy, Debug)]
pub struct ShotOptions {
    pub target: Target,
    pub cursor: bool,
}

pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var("XDG_SESSION_TYPE")
            .map(|t| t != "x11")
            .unwrap_or(true)
}

/// Hvatanje aktivnog prozora ima smisla samo na X11 (Wayland ne dozvoljava tuđe prozore).
pub fn active_window_supported() -> bool {
    !is_wayland()
}

pub fn capture(opts: ShotOptions) -> Result<RgbaImage> {
    if is_wayland() {
        capture_wayland(opts)
    } else {
        capture_x11(opts)
    }
}

fn capture_wayland(opts: ShotOptions) -> Result<RgbaImage> {
    let conn = libwayshot::WayshotConnection::new()
        .map_err(|e| anyhow!("Kompozitor ne podržava wlr-screencopy: {e}"))?;
    let img = conn
        .screenshot_all(opts.cursor)
        .map_err(|e| anyhow!("Hvatanje ekrana nije uspelo: {e}"))?;
    let (w, h) = (img.width(), img.height());
    RgbaImage::from_raw(w, h, img.into_raw()).ok_or_else(|| anyhow!("Neispravan bafer"))
}

fn capture_x11(opts: ShotOptions) -> Result<RgbaImage> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{self, ConnectionExt, ImageFormat};

    let (conn, screen_num) = x11rb::connect(None).map_err(|e| anyhow!("X11 veza: {e}"))?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    // Podrazumevano ceo ekran…
    let (mut x, mut y, mut w, mut h) = (0i16, 0i16, screen.width_in_pixels, screen.height_in_pixels);

    // …ili aktivni prozor (_NET_ACTIVE_WINDOW), kao u lximage-qt.
    if opts.target == Target::ActiveWindow {
        let atom = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
            .reply()?
            .atom;
        let prop = conn
            .get_property(false, root, atom, xproto::AtomEnum::WINDOW, 0, 1)?
            .reply()?;
        if let Some(win) = prop.value32().and_then(|mut v| v.next()).filter(|w| *w != 0) {
            let geo = conn.get_geometry(win)?.reply()?;
            let tr = conn.translate_coordinates(win, root, 0, 0)?.reply()?;
            // Ograniči na ekran (prozor može viriti van).
            let x0 = tr.dst_x.max(0);
            let y0 = tr.dst_y.max(0);
            let x1 = (tr.dst_x as i32 + geo.width as i32).min(w as i32);
            let y1 = (tr.dst_y as i32 + geo.height as i32).min(h as i32);
            if x1 > x0 as i32 && y1 > y0 as i32 {
                x = x0;
                y = y0;
                w = (x1 - x0 as i32) as u16;
                h = (y1 - y0 as i32) as u16;
            }
        }
    }

    let reply = conn
        .get_image(ImageFormat::Z_PIXMAP, root, x, y, w, h, !0)?
        .reply()
        .map_err(|e| anyhow!("GetImage nije uspeo: {e}"))?;

    let setup = conn.setup();
    let fmt = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == reply.depth)
        .ok_or_else(|| anyhow!("Nepoznat format piksela"))?;
    if fmt.bits_per_pixel != 32 || setup.image_byte_order != xproto::ImageOrder::LSB_FIRST {
        return Err(anyhow!(
            "Nepodržan X11 format ({} bpp) – podržano je samo 32 bpp little-endian",
            fmt.bits_per_pixel
        ));
    }

    // BGRX → RGBA
    let mut data = reply.data;
    for px in data.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    RgbaImage::from_raw(w as u32, h as u32, data).ok_or_else(|| anyhow!("Neispravan bafer"))
}

/// "screenshot-20261118-081500.png" (lokalno vreme)
pub fn default_file_name() -> String {
    chrono::Local::now()
        .format("screenshot-%Y%m%d-%H%M%S.png")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_shape() {
        let n = default_file_name();
        assert!(n.starts_with("screenshot-") && n.ends_with(".png"));
        assert_eq!(n.len(), "screenshot-20261118-081500.png".len());
    }
}
