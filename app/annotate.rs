//! Anotacije (pravougaonik, elipsa, strelica, olovka) i crop.
//! Crta se sa tiny-skia (anti-aliasing), koji je već u build-u preko resvg-a.

use image::RgbaImage;
use resvg::tiny_skia::{
    FillRule, IntSize, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke,
    Transform,
};
use resvg::usvg;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Rect,
    Ellipse,
    Arrow,
    Pen,
}

pub const PALETTE: [[u8; 4]; 6] = [
    [255, 59, 48, 255],
    [255, 204, 0, 255],
    [52, 199, 89, 255],
    [10, 132, 255, 255],
    [255, 255, 255, 255],
    [0, 0, 0, 255],
];

/// Debljina u pikselima slike: nivo (1..) skaliran veličinom slike da linija bude vidljiva i na 4K.
pub fn stroke_scale(img: &RgbaImage) -> f32 {
    (img.width().max(img.height()) as f32 / 1200.0).max(1.0)
}

fn to_pixmap(img: &RgbaImage) -> Option<Pixmap> {
    let mut data = img.as_raw().clone();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(img.width(), img.height())?)
}

fn from_pixmap(pm: Pixmap, w: u32, h: u32) -> RgbaImage {
    let mut buf = pm.take();
    for px in buf.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, buf).expect("isti broj piksela")
}

/// Dve tačke vrha strelice (krila) za dužinu/debljinu `w`.
pub fn arrow_head(p0: (f32, f32), p1: (f32, f32), w: f32) -> ((f32, f32), (f32, f32)) {
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (ux, uy) = (dx / len, dy / len);
    let head = (w * 4.5).min(len * 0.6).max(w * 2.0);
    let (s, c) = (0.5f32.sin(), 0.5f32.cos()); // ~28°
    let back = |sign: f32| {
        (
            p1.0 - head * (ux * c - sign * uy * s),
            p1.1 - head * (uy * c + sign * ux * s),
        )
    };
    (back(1.0), back(-1.0))
}

pub fn draw(img: &RgbaImage, shape: Shape, pts: &[(f32, f32)], color: [u8; 4], width: f32) -> RgbaImage {
    let Some(&first) = pts.first() else { return img.clone() };
    let last = *pts.last().unwrap();
    let Some(mut pm) = to_pixmap(img) else { return img.clone() };

    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: width.max(1.0),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let path = match shape {
        Shape::Rect | Shape::Ellipse => {
            let (x0, x1) = (first.0.min(last.0), first.0.max(last.0));
            let (y0, y1) = (first.1.min(last.1), first.1.max(last.1));
            let Some(r) = Rect::from_ltrb(x0, y0, x1.max(x0 + 1.0), y1.max(y0 + 1.0)) else {
                return img.clone();
            };
            if shape == Shape::Rect {
                Some(PathBuilder::from_rect(r))
            } else {
                PathBuilder::from_oval(r)
            }
        }
        Shape::Arrow => {
            let (a, b) = arrow_head(first, last, stroke.width);
            // Telo staje malo pre vrha da vrh ostane oštar.
            let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let mut pb = PathBuilder::new();
            pb.move_to(first.0, first.1);
            pb.line_to(mid.0, mid.1);
            if let Some(line) = pb.finish() {
                pm.stroke_path(&line, &paint, &stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(last.0, last.1);
            pb.line_to(a.0, a.1);
            pb.line_to(b.0, b.1);
            pb.close();
            pb.finish()
        }
        Shape::Pen => {
            let mut pb = PathBuilder::new();
            pb.move_to(first.0, first.1);
            if pts.len() == 1 {
                pb.line_to(first.0 + 0.01, first.1);
            }
            for p in &pts[1..] {
                pb.line_to(p.0, p.1);
            }
            pb.finish()
        }
    };

    if let Some(path) = path {
        if shape == Shape::Arrow {
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            pm.stroke_path(&path, &paint, &Stroke { width: 1.0, ..stroke }, Transform::identity(), None);
        } else {
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
    from_pixmap(pm, img.width(), img.height())
}

fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    })
    .clone()
}

/// Učitava sistemske fontove unapred (traje sekund-dve), da prvi tekst ne zastane.
pub fn warm_fonts() {
    let _ = fonts();
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Upisuje jednu liniju teksta (gornji levi ugao = x,y). None ako nema fonta ili je tekst prazan.
/// Renderuje se preko resvg-a, pa radi shaping (ćirilica, dijakritici) sa sistemskim fontovima.
pub fn draw_text(img: &RgbaImage, text: &str, x: f32, y: f32, size: f32, color: [u8; 4]) -> Option<RgbaImage> {
    if text.trim().is_empty() {
        return None;
    }
    let (w, h) = img.dimensions();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><text x="{x}" y="{by}" font-family="sans-serif" font-size="{size}" font-weight="600" fill="rgb({},{},{})" fill-opacity="{}">{}</text></svg>"#,
        color[0],
        color[1],
        color[2],
        color[3] as f32 / 255.0,
        xml_escape(text),
        by = y + size * 0.8,
    );
    let opt = usvg::Options {
        fontdb: fonts(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(&svg, &opt).ok()?;
    let mut layer = Pixmap::new(w, h)?;
    resvg::render(&tree, Transform::identity(), &mut layer.as_mut());
    // Bez fonta tekst se tiho odbaci → sloj ostaje prazan.
    if layer.data().iter().all(|b| *b == 0) {
        return None;
    }
    let mut base = to_pixmap(img)?;
    base.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    Some(from_pixmap(base, w, h))
}

/// SVG putanja u koordinatama slike za prikaz uživo (Slint `Path`).
pub fn preview_path(shape: Option<Shape>, pts: &[(f32, f32)], width: f32) -> String {
    let Some(&first) = pts.first() else { return String::new() };
    let last = *pts.last().unwrap();
    match shape {
        // None = crop: obični pravougaonik
        None | Some(Shape::Rect) => format!(
            "M {} {} L {} {} L {} {} L {} {} Z",
            first.0, first.1, last.0, first.1, last.0, last.1, first.0, last.1
        ),
        Some(Shape::Ellipse) => {
            let (cx, cy) = ((first.0 + last.0) / 2.0, (first.1 + last.1) / 2.0);
            let (rx, ry) = (((last.0 - first.0) / 2.0).abs().max(0.5), ((last.1 - first.1) / 2.0).abs().max(0.5));
            format!(
                "M {} {} A {rx} {ry} 0 1 0 {} {} A {rx} {ry} 0 1 0 {} {} Z",
                cx - rx, cy, cx + rx, cy, cx - rx, cy
            )
        }
        Some(Shape::Arrow) => {
            let (a, b) = arrow_head(first, last, width);
            format!(
                "M {} {} L {} {} M {} {} L {} {} L {} {}",
                first.0, first.1, last.0, last.1, a.0, a.1, last.0, last.1, b.0, b.1
            )
        }
        Some(Shape::Pen) => {
            let mut s = format!("M {} {}", first.0, first.1);
            if pts.len() == 1 {
                s.push_str(&format!(" L {} {}", first.0 + 0.1, first.1));
            }
            for p in &pts[1..] {
                s.push_str(&format!(" L {} {}", p.0, p.1));
            }
            s
        }
    }
}

/// Crop pravougaonik (x0,y0,x1,y1 u pikselima slike) → nova slika; None ako je premali.
pub fn crop(img: &RgbaImage, r: (f32, f32, f32, f32)) -> Option<RgbaImage> {
    let (iw, ih) = img.dimensions();
    let x0 = r.0.min(r.2).max(0.0).round() as u32;
    let y0 = r.1.min(r.3).max(0.0).round() as u32;
    let x1 = (r.0.max(r.2).round().max(0.0) as u32).min(iw);
    let y1 = (r.1.max(r.3).round().max(0.0) as u32).min(ih);
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return None;
    }
    Some(image::imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn white(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]))
    }

    #[test]
    fn rect_draws_border_not_interior() {
        let out = draw(&white(100, 100), Shape::Rect, &[(20.0, 20.0), (80.0, 80.0)], [255, 0, 0, 255], 4.0);
        assert_eq!(out.get_pixel(20, 50).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(50, 50).0, [255, 255, 255, 255]);
        assert_eq!(out.get_pixel(5, 5).0, [255, 255, 255, 255]);
    }

    #[test]
    fn ellipse_and_pen_and_arrow_paint_something() {
        for (shape, pts) in [
            (Shape::Ellipse, vec![(10.0, 10.0), (90.0, 60.0)]),
            (Shape::Pen, vec![(10.0, 10.0), (50.0, 50.0), (90.0, 20.0)]),
            (Shape::Arrow, vec![(10.0, 90.0), (90.0, 10.0)]),
            (Shape::Pen, vec![(40.0, 40.0)]), // samo klik = tačka
        ] {
            let out = draw(&white(100, 100), shape, &pts, [0, 0, 255, 255], 5.0);
            assert!(out.pixels().any(|p| p.0 == [0, 0, 255, 255]), "{shape:?}");
        }
    }

    #[test]
    fn arrow_tip_is_at_end() {
        let out = draw(&white(100, 100), Shape::Arrow, &[(10.0, 50.0), (90.0, 50.0)], [0, 0, 0, 255], 4.0);
        assert_eq!(out.get_pixel(80, 50).0, [0, 0, 0, 255]);
        assert_eq!(out.get_pixel(95, 50).0, [255, 255, 255, 255]);
    }

    #[test]
    fn crop_clamps_and_rejects_tiny() {
        let img = white(100, 50);
        let c = crop(&img, (-10.0, 10.0, 60.0, 200.0)).unwrap();
        assert_eq!(c.dimensions(), (60, 40));
        assert!(crop(&img, (5.0, 5.0, 5.5, 30.0)).is_none());
        // obrnut smer vučenja
        assert_eq!(crop(&img, (60.0, 40.0, 10.0, 10.0)).unwrap().dimensions(), (50, 30));
    }

    #[test]
    fn preview_strings_not_empty() {
        for s in [None, Some(Shape::Rect), Some(Shape::Ellipse), Some(Shape::Arrow), Some(Shape::Pen)] {
            assert!(preview_path(s, &[(1.0, 2.0), (30.0, 40.0)], 4.0).starts_with('M'));
        }
        assert!(preview_path(None, &[], 4.0).is_empty());
    }

    #[test]
    fn text_renders_when_fonts_exist() {
        let out = draw_text(&white(300, 80), "Test ĆčŠ", 10.0, 10.0, 32.0, [200, 0, 0, 255]);
        // Okruženje bez ijednog fonta (CI) → None je dozvoljeno, ali ako radi mora da menja piksele.
        if let Some(o) = out {
            assert!(o.pixels().any(|p| p.0[0] > 150 && p.0[1] < 80));
            assert_eq!(o.get_pixel(299, 79).0, [255, 255, 255, 255]);
        }
        assert!(draw_text(&white(10, 10), "   ", 0.0, 0.0, 12.0, [0, 0, 0, 255]).is_none());
    }

    #[test]
    fn transparent_image_keeps_alpha() {
        let img = RgbaImage::new(20, 20);
        let out = draw(&img, Shape::Rect, &[(2.0, 2.0), (18.0, 18.0)], [255, 0, 0, 255], 2.0);
        assert_eq!(out.get_pixel(10, 10).0[3], 0);
        assert_eq!(out.get_pixel(2, 10).0, [255, 0, 0, 255]);
    }
}
