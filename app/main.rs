mod annotate;
mod histogram;
mod loader;
mod limits;
mod ops;
mod screenshot;
mod settings;
mod state;

use anyhow::Result;
use image::RgbaImage;
use loader::{Decoded, Frame, Thumb};
use ops::Channel;
use settings::Settings;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use state::ViewerState;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

slint::include_modules!();

// =====================================================================
//  Pozadinski radnici → UI nit
// =====================================================================

enum Request {
    Load { path: PathBuf, display: bool },
}

enum Response {
    Loaded {
        path: PathBuf,
        display: bool,
        result: Result<Decoded, String>,
    },
    Thumb {
        gen: u64,
        index: usize,
        thumb: Option<Thumb>,
    },
    Histogram(u64, Box<histogram::Histogram>),
    Shot(Result<RgbaImage, String>),
}

thread_local! {
    /// Funkcija koja prazni red odgovora; živi samo na UI niti.
    static DRAIN: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Budi UI nit iz bilo kog thread-a. Nema pollinga: kad nema posla, CPU miruje.
fn wake() {
    let _ = slint::invoke_from_event_loop(|| {
        let f = DRAIN.with(|d| d.borrow().clone());
        if let Some(f) = f {
            f();
        }
    });
}

fn spawn_loader(resp_tx: mpsc::Sender<Response>) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            while let Ok(r) = rx.try_recv() {
                batch.push(r);
            }
            // Ako korisnik brzo lista, dekodiramo samo poslednju traženu sliku.
            let last_display = batch
                .iter()
                .rposition(|r| matches!(r, Request::Load { display: true, .. }));
            let mut ordered: Vec<(PathBuf, bool)> = Vec::new();
            if let Some(i) = last_display {
                let Request::Load { path, .. } = &batch[i];
                ordered.push((path.clone(), true));
            }
            let mut seen = HashSet::new();
            for r in &batch {
                let Request::Load { path, display } = r;
                if !*display && seen.insert(path.clone()) {
                    ordered.push((path.clone(), false));
                }
            }
            for (path, display) in ordered {
                let result = loader::load(&path).map_err(|e| format!("{e:#}"));
                let _ = resp_tx.send(Response::Loaded {
                    path,
                    display,
                    result,
                });
                wake();
            }
        }
    });
    tx
}

// =====================================================================
//  Kontekst aplikacije
// =====================================================================

type HistogramJob = (u64, std::sync::Weak<RgbaImage>);

fn histogram_worker(tx: mpsc::Sender<Response>) -> mpsc::Sender<HistogramJob> {
    let (send, recv) = mpsc::channel::<HistogramJob>();
    std::thread::spawn(move || {
        while let Ok(first) = recv.recv() {
            let (id, pixels) = recv.try_iter().last().unwrap_or(first);
            let Some(image) = pixels.upgrade() else { continue };
            let bins = histogram::count(image.as_raw());
            if tx.send(Response::Histogram(id, bins)).is_err() {
                return;
            }
            wake();
        }
    });
    send
}

struct ThumbnailBatch {
    gen: u64,
    jobs: Vec<(usize, PathBuf)>,
}

// A single decoder switches to the latest viewport between images.
fn thumbnail_worker(tx: mpsc::Sender<Response>) -> mpsc::Sender<ThumbnailBatch> {
    let (send, recv) = mpsc::channel::<ThumbnailBatch>();
    std::thread::spawn(move || {
        while let Ok(mut batch) = recv.recv() {
            loop {
                for newer in recv.try_iter() {
                    batch = newer;
                }
                let Some((index, path)) = batch.jobs.pop() else { break };
                let thumb = loader::make_thumbnail(&path, 128);
                if tx.send(Response::Thumb { gen: batch.gen, index, thumb }).is_err() {
                    return;
                }
                wake();
            }
        }
    });
    send
}

struct Current {
    path: Option<PathBuf>,
    image: Arc<RgbaImage>,
    frames: Vec<Frame>,
    frame_idx: usize,
    format: String,
    file_size: u64,
    saved: std::sync::Weak<RgbaImage>,
    /// Prethodna stanja slike za Ctrl+Z (rotacija, crop, anotacije).
    history: Vec<Arc<RgbaImage>>,
}

impl Current {
    fn modified(&self) -> bool {
        self.saved.as_ptr() != Arc::as_ptr(&self.image)
    }
}

#[derive(Default)]
struct ToolState {
    dragging: bool,
    pts: Vec<(f32, f32)>,
    /// Izabrana oblast za crop (čeka Enter).
    crop: Option<(f32, f32, f32, f32)>,
}

fn shape_of(tool: i32) -> Option<annotate::Shape> {
    match tool {
        2 => Some(annotate::Shape::Rect),
        3 => Some(annotate::Shape::Ellipse),
        4 => Some(annotate::Shape::Arrow),
        5 => Some(annotate::Shape::Pen),
        _ => None,
    }
}

struct Ctx {
    win: slint::Weak<ImageViewerWindow>,
    state: RefCell<ViewerState>,
    settings: RefCell<Settings>,
    cache: RefCell<HashMap<PathBuf, Rc<Decoded>>>,
    prefetching: RefCell<HashSet<PathBuf>>,
    cur: RefCell<Option<Current>>,
    req_tx: mpsc::Sender<Request>,
    resp_tx: mpsc::Sender<Response>,
    resp_rx: mpsc::Receiver<Response>,
    thumbs: Rc<VecModel<ThumbItem>>,
    histogram_tx: mpsc::Sender<HistogramJob>,
    histogram_id: Cell<u64>,
    bins: RefCell<Option<Box<histogram::Histogram>>>,
    thumb_gen: Cell<u64>,
    thumb_tx: mpsc::Sender<ThumbnailBatch>,
    viewport: Cell<(usize, usize)>,
    loaded_range: Cell<(usize, usize)>,
    exif_model: Rc<VecModel<ExifRow>>,
    recent_model: Rc<VecModel<SharedString>>,
    anim_timer: Timer,
    slide_timer: Timer,
    toast_timer: Timer,
    capture_timer: Timer,
    clipboard: RefCell<Option<arboard::Clipboard>>,
    dialog: ScreenshotDialog,
    region: RefCell<Option<RegionWindow>>,
    main_visible: Cell<bool>,
    pending_region: Cell<bool>,
    tool: RefCell<ToolState>,
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

fn file_name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl Ctx {
    fn win(&self) -> Option<ImageViewerWindow> {
        self.win.upgrade()
    }

    // ---------------- obaveštenja ----------------

    fn toast(self: &Rc<Self>, msg: &str) {
        if let Some(w) = self.win() {
            w.set_toast(msg.into());
        }
        let weak = self.win.clone();
        self.toast_timer
            .start(TimerMode::SingleShot, Duration::from_millis(2600), move || {
                if let Some(w) = weak.upgrade() {
                    w.set_toast("".into());
                }
            });
    }

    // ---------------- otvaranje ----------------

    fn open_path(self: &Rc<Self>, file: &Path) {
        if !self.confirm_leave() {
            return;
        }
        let dir = file.parent().filter(|p| !p.as_os_str().is_empty());
        let dir = dir.unwrap_or_else(|| Path::new("."));
        let mut images = loader::collect_images_from_dir(dir);
        let idx = match images.iter().position(|p| p == file) {
            Some(i) => i,
            None => {
                images.insert(0, file.to_path_buf());
                0
            }
        };
        self.open_list(images, idx);
        self.settings.borrow_mut().push_recent(file);
        self.refresh_recent();
    }

    fn open_list(self: &Rc<Self>, images: Vec<PathBuf>, start: usize) {
        self.cache.borrow_mut().clear();
        self.prefetching.borrow_mut().clear();
        self.state.borrow_mut().load_images(images, start);
        self.rebuild_thumbs();
        self.show_current();
    }

    fn refresh_recent(&self) {
        let rows: Vec<SharedString> = self
            .settings
            .borrow()
            .recent
            .iter()
            .map(|r| {
                let p = Path::new(r);
                let parent = p
                    .parent()
                    .and_then(|d| d.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                format!("{}   —   {}", file_name_of(p), parent).into()
            })
            .collect();
        self.recent_model.set_vec(rows);
    }

    // ---------------- sličice ----------------

    fn rebuild_thumbs(self: &Rc<Self>) {
        let (paths, cur) = {
            let s = self.state.borrow();
            (s.images.clone(), s.index)
        };
        let items: Vec<ThumbItem> = paths
            .iter()
            .enumerate()
            .map(|(i, p)| ThumbItem {
                name: file_name_of(p).into(),
                thumb: slint::Image::default(),
                current: i == cur,
            })
            .collect();
        self.thumbs.set_vec(items);

        self.loaded_range.set((0, 0));
        let (first, count) = self.viewport.get();
        self.request_thumbs(first, count);
    }

    fn request_thumbs(&self, first: usize, count: usize) {
        self.viewport.set((first, count));
        let range = limits::thumbnail_range(first, count, self.thumbs.row_count());
        let (start, end) = self.loaded_range.replace((range.start, range.end));
        for i in start..end {
            if !range.contains(&i) {
                if let Some(mut row) = self.thumbs.row_data(i) {
                    row.thumb = slint::Image::default();
                    self.thumbs.set_row_data(i, row);
                }
            }
        }
        let state = self.state.borrow();
        let mut jobs = Vec::new();
        for i in range {
            if self.thumbs.row_data(i).is_some_and(|row| row.thumb.size().width == 0) {
                if let Some(path) = state.images.get(i) {
                    jobs.push((i, path.clone()));
                }
            }
        }
        jobs.sort_by_key(|(i, _)| std::cmp::Reverse(i.abs_diff(first + count / 2)));
        let gen = self.thumb_gen.get() + 1;
        self.thumb_gen.set(gen);
        let _ = self.thumb_tx.send(ThumbnailBatch { gen, jobs });
    }

    fn set_thumb_current(&self, idx: usize, value: bool) {
        if let Some(mut row) = self.thumbs.row_data(idx) {
            if row.current != value {
                row.current = value;
                self.thumbs.set_row_data(idx, row);
            }
        }
    }

    // ---------------- navigacija ----------------

    fn show_index(self: &Rc<Self>, idx: usize) {
        let old = self.state.borrow().index;
        if idx >= self.state.borrow().len() || !self.confirm_leave() {
            return;
        }
        if self.state.borrow_mut().goto(idx).is_none() {
            return;
        }
        self.set_thumb_current(old, false);
        self.set_thumb_current(idx, true);
        self.show_current();
    }

    fn step(self: &Rc<Self>, delta: isize) {
        let target = self.state.borrow().neighbor(delta);
        if let Some(i) = target {
            self.show_index(i);
        }
    }

    fn show_current(self: &Rc<Self>) {
        let (path, idx, n) = {
            let s = self.state.borrow();
            (s.current_path().cloned(), s.index, s.len())
        };
        let Some(win) = self.win() else { return };
        let Some(path) = path else {
            self.clear_view();
            return;
        };
        win.set_current_index(idx as i32);
        win.set_index_text(format!("{} / {}", idx + 1, n).into());

        let cached = self.cache.borrow().get(&path).cloned();
        match cached {
            Some(d) => self.apply_decoded(Some(path), d),
            None => {
                // Ne dozvoli izmene stare slike dok se čeka nova.
                self.clear_view();
                win.set_index_text(format!("{} / {}", idx + 1, n).into());
                win.set_file_name(file_name_of(&path).into());
                let _ = self.req_tx.send(Request::Load {
                    path,
                    display: true,
                });
            }
        }
    }

    fn clear_view(self: &Rc<Self>) {
        self.anim_timer.stop();
        *self.cur.borrow_mut() = None;
        self.reset_tool(true);
        self.sync_edit_state();
        self.exif_model.set_vec(Vec::new());
        if let Some(w) = self.win() {
            w.set_current_image(slint::Image::default());
            w.set_file_name("".into());
            w.set_file_meta("".into());
            w.set_index_text("".into());
            w.set_pixel_text("".into());
            w.set_animated(false);
            w.set_window_title("WaveView".into());
        }
    }

    fn apply_decoded(self: &Rc<Self>, path: Option<PathBuf>, d: Rc<Decoded>) {
        self.anim_timer.stop();
        *self.cur.borrow_mut() = Some(Current {
            path: path.clone(),
            image: d.image.clone(),
            frames: d.frames.clone(),
            frame_idx: 0,
            format: d.format.clone(),
            file_size: d.file_size,
            saved: if path.is_some() { Arc::downgrade(&d.image) } else { Default::default() },
            history: Vec::new(),
        });
        self.reset_tool(true);
        self.sync_edit_state();
        self.exif_model.set_vec(
            d.exif
                .iter()
                .map(|(k, v)| ExifRow {
                    key: k.as_str().into(),
                    value: v.as_str().into(),
                })
                .collect::<Vec<_>>(),
        );
        if let Some(w) = self.win() {
            w.set_fit_mode(true);
            w.set_pan_x(0.0);
            w.set_pan_y(0.0);
            w.set_animated(!d.frames.is_empty());
            w.set_pixel_text("".into());
        }
        self.refresh_view();
        self.refresh_status();
        if !d.frames.is_empty() {
            self.start_animation();
        }
        self.prefetch_neighbors();
    }

    fn prefetch_neighbors(self: &Rc<Self>) {
        let (cur, next, prev) = {
            let s = self.state.borrow();
            let at = |i: Option<usize>| i.and_then(|i| s.images.get(i).cloned());
            (
                s.current_path().cloned(),
                at(s.neighbor(1)),
                at(s.neighbor(-1)),
            )
        };
        let keep: Vec<PathBuf> = [cur.clone(), next.clone(), prev.clone()]
            .into_iter()
            .flatten()
            .collect();
        self.cache.borrow_mut().retain(|k, _| keep.contains(k));
        for p in [next, prev].into_iter().flatten() {
            if Some(&p) == cur.as_ref() || self.cache.borrow().contains_key(&p) {
                continue;
            }
            if self.prefetching.borrow_mut().insert(p.clone()) {
                let _ = self.req_tx.send(Request::Load {
                    path: p,
                    display: false,
                });
            }
        }
    }

    // ---------------- prikaz ----------------

    fn request_histogram(&self) {
        let Some(w) = self.win() else { return };
        let id = self.histogram_id.get() + 1;
        self.histogram_id.set(id);
        self.bins.borrow_mut().take();
        w.set_histogram(ModelRc::default());
        if w.get_show_info() && !w.get_zen() {
            if let Some(c) = self.cur.borrow().as_ref() {
                let _ = self.histogram_tx.send((id, Arc::downgrade(&c.image)));
            }
        }
    }

    fn display_histogram(&self) {
        let Some(w) = self.win() else { return };
        let bins = self.bins.borrow();
        let Some(bins) = bins.as_ref() else { return };
        let channel = (w.get_channel() - 1).clamp(0, 4) as usize;
        let bars = histogram::heights(&bins[channel]);
        w.set_histogram(ModelRc::from(Rc::new(VecModel::from(bars))));
    }

    fn refresh_view(&self) {
        let Some(win) = self.win() else { return };
        let channel = Channel::from_index(win.get_channel());
        let cur = self.cur.borrow();
        let Some(c) = cur.as_ref() else { return };
        let src: &RgbaImage = if c.frames.is_empty() {
            &c.image
        } else {
            &c.frames[c.frame_idx].image
        };
        let img = if channel == Channel::Rgba {
            ops::to_slint(src)
        } else {
            ops::to_slint(&ops::apply_channel(src, channel))
        };
        win.set_current_image(img);
        win.set_channel_name(
            match channel {
                Channel::Rgba => "",
                Channel::Rgb => "RGB",
                Channel::Red => "R",
                Channel::Green => "G",
                Channel::Blue => "B",
                Channel::Alpha => "A",
            }
            .into(),
        );
    }

    fn refresh_status(&self) {
        let Some(win) = self.win() else { return };
        let cur = self.cur.borrow();
        let Some(c) = cur.as_ref() else { return };
        let name = match &c.path {
            Some(p) => file_name_of(p),
            None => "Snimak ekrana".to_string(),
        };
        let star = if c.modified() { " *" } else { "" };
        win.set_file_name(format!("{name}{star}").into());
        let size = if c.file_size > 0 {
            format!("  •  {}", human_size(c.file_size))
        } else {
            String::new()
        };
        win.set_file_meta(
            format!(
                "{} × {}{}  •  {}",
                c.image.width(),
                c.image.height(),
                size,
                c.format
            )
            .into(),
        );
        win.set_window_title(format!("{name}{star} — WaveView").into());
    }

    fn start_animation(self: &Rc<Self>) {
        let delay = match self.cur.borrow().as_ref() {
            Some(c) if !c.frames.is_empty() => c.frames[0].delay,
            _ => return,
        };
        let ctx = self.clone();
        self.anim_timer
            .start(TimerMode::Repeated, delay, move || ctx.advance_frame());
    }

    fn advance_frame(self: &Rc<Self>) {
        let next_delay = {
            let mut cur = self.cur.borrow_mut();
            let Some(c) = cur.as_mut() else { return };
            if c.frames.is_empty() {
                return;
            }
            c.frame_idx = (c.frame_idx + 1) % c.frames.len();
            c.frames[c.frame_idx].delay
        };
        self.refresh_view();
        self.anim_timer.set_interval(next_delay);
    }

    fn set_channel(self: &Rc<Self>, ch: i32) {
        if let Some(w) = self.win() {
            // Isti taster dvaput vraća na normalan prikaz.
            let ch = if w.get_channel() == ch { 0 } else { ch };
            w.set_channel(ch);
        }
        self.refresh_view();
        self.display_histogram();
    }

    /// Zamenjuje sliku novom (uz istoriju za opoziv) i osvežava prikaz.
    fn commit_image(self: &Rc<Self>, new: RgbaImage, reset_view: bool) {
        {
            let mut cur = self.cur.borrow_mut();
            let Some(c) = cur.as_mut() else { return };
            let old = std::mem::replace(&mut c.image, Arc::new(new));
            c.history.push(old);
            let keep = limits::history_limit(c.history.iter().rev().map(|img| img.as_raw().len()));
            c.history.drain(..c.history.len() - keep);
        }
        if reset_view {
            if let Some(w) = self.win() {
                w.set_fit_mode(true);
                w.set_pan_x(0.0);
                w.set_pan_y(0.0);
            }
        }
        self.sync_edit_state();
        self.refresh_view();
        self.refresh_status();
    }

    fn transform(self: &Rc<Self>, f: impl Fn(&RgbaImage) -> RgbaImage, reset_view: bool) {
        let new = {
            let cur = self.cur.borrow();
            let Some(c) = cur.as_ref() else { return };
            if !c.frames.is_empty() {
                return;
            }
            f(&c.image)
        };
        self.commit_image(new, reset_view);
    }

    /// can-undo i debljina linije prema veličini slike.
    fn sync_edit_state(&self) {
        self.request_histogram();
        let (Some(w), cur) = (self.win(), self.cur.borrow()) else { return };
        match cur.as_ref() {
            Some(c) => {
                w.set_can_undo(!c.history.is_empty());
                w.set_ann_scale(annotate::stroke_scale(&c.image));
            }
            None => w.set_can_undo(false),
        }
    }

    fn undo(self: &Rc<Self>) {
        let restored = {
            let mut cur = self.cur.borrow_mut();
            let Some(c) = cur.as_mut() else { return };
            match c.history.pop() {
                Some(prev) => {
                    c.image = prev;
                    true
                }
                None => false,
            }
        };
        if !restored {
            self.toast("Nema šta da se poništi");
            return;
        }
        self.reset_tool(false);
        if let Some(w) = self.win() {
            w.set_fit_mode(true);
        }
        self.sync_edit_state();
        self.refresh_view();
        self.refresh_status();
    }

    /// `close` = isključi i sam alat (kad se promeni slika).
    fn reset_tool(&self, close: bool) {
        *self.tool.borrow_mut() = ToolState::default();
        if let Some(w) = self.win() {
            w.set_preview_path("".into());
            if close {
                w.set_tool(0);
            }
        }
    }

    fn tool_event(self: &Rc<Self>, phase: i32, x: f32, y: f32) {
        let Some(win) = self.win() else { return };
        let tool = win.get_tool();
        let (dims, scale) = match self.cur.borrow().as_ref() {
            Some(c) => ((c.image.width() as f32, c.image.height() as f32), annotate::stroke_scale(&c.image)),
            None => return,
        };
        let clamp = |p: (f32, f32)| (p.0.clamp(0.0, dims.0), p.1.clamp(0.0, dims.1));
        let p = clamp((x, y));
        let shape = shape_of(tool);
        let width_px = win.get_ann_width() as f32 * scale;

        match phase {
            0 => {
                let mut ts = self.tool.borrow_mut();
                ts.dragging = true;
                ts.pts = vec![p];
                ts.crop = None;
            }
            1 => {
                let mut ts = self.tool.borrow_mut();
                if !ts.dragging {
                    return;
                }
                if shape == Some(annotate::Shape::Pen) {
                    let far = ts.pts.last().map(|l| (l.0 - p.0).hypot(l.1 - p.1) > 0.8).unwrap_or(true);
                    if far {
                        ts.pts.push(p);
                    }
                } else {
                    ts.pts.truncate(1);
                    ts.pts.push(p);
                }
                win.set_preview_path(annotate::preview_path(shape, &ts.pts, width_px).into());
            }
            _ => {
                let pts = {
                    let mut ts = self.tool.borrow_mut();
                    if !ts.dragging {
                        return;
                    }
                    ts.dragging = false;
                    if shape != Some(annotate::Shape::Pen) {
                        ts.pts.truncate(1);
                    }
                    ts.pts.push(p);
                    ts.pts.clone()
                };
                if tool == 1 {
                    let (a, b) = (pts[0], *pts.last().unwrap());
                    if (a.0 - b.0).abs() < 4.0 || (a.1 - b.1).abs() < 4.0 {
                        self.reset_tool(false);
                    } else {
                        self.tool.borrow_mut().crop = Some((a.0, a.1, b.0, b.1));
                        win.set_preview_path(annotate::preview_path(None, &pts, 2.0).into());
                    }
                } else if let Some(shape) = shape {
                    let color = annotate::PALETTE[(win.get_ann_color_index().max(0) as usize).min(5)];
                    let new = {
                        let cur = self.cur.borrow();
                        let Some(c) = cur.as_ref() else { return };
                        annotate::draw(&c.image, shape, &pts, color, width_px)
                    };
                    self.reset_tool(false);
                    self.commit_image(new, false);
                }
            }
        }
    }

    fn text_commit(self: &Rc<Self>, text: &str, x: f32, y: f32) {
        let Some(win) = self.win() else { return };
        let color = annotate::PALETTE[(win.get_ann_color_index().max(0) as usize).min(5)];
        let out = {
            let cur = self.cur.borrow();
            let Some(c) = cur.as_ref() else { return };
            // veličina fonta: nivo debljine 3 ≈ 24 px na slici širine ≤1200
            let size = (win.get_ann_width() as f32 + 3.0) * 4.0 * annotate::stroke_scale(&c.image);
            annotate::draw_text(&c.image, text, x, y, size, color)
        };
        match out {
            Some(img) => self.commit_image(img, false),
            None if text.trim().is_empty() => {}
            None => self.toast("Tekst nije iscrtan (nema sistemskih fontova?)"),
        }
    }

    fn apply_crop(self: &Rc<Self>) {
        let rect = self.tool.borrow().crop;
        let Some(rect) = rect else {
            self.toast("Prvo povuci pravougaonik preko slike");
            return;
        };
        let new = self
            .cur
            .borrow()
            .as_ref()
            .and_then(|c| annotate::crop(&c.image, rect));
        match new {
            Some(img) => {
                self.reset_tool(true);
                self.commit_image(img, true);
            }
            None => self.toast("Oblast je premala"),
        }
    }

    fn hover_pixel(&self, x: f32, y: f32) {
        let Some(win) = self.win() else { return };
        let cur = self.cur.borrow();
        let Some(c) = cur.as_ref() else { return };
        let (xi, yi) = (x.floor() as i64, y.floor() as i64);
        if xi < 0 || yi < 0 || xi >= c.image.width() as i64 || yi >= c.image.height() as i64 {
            win.set_pixel_text("".into());
            return;
        }
        let p = c.image.get_pixel(xi as u32, yi as u32).0;
        win.set_pixel_text(
            format!(
                "X {xi}  Y {yi}   RGBA {} {} {} {}   #{:02X}{:02X}{:02X}",
                p[0], p[1], p[2], p[3], p[0], p[1], p[2]
            )
            .into(),
        );
        win.set_pixel_color(slint::Color::from_argb_u8(p[3], p[0], p[1], p[2]));
    }

    // ---------------- slajdšou ----------------

    fn toggle_slideshow(self: &Rc<Self>) {
        let Some(w) = self.win() else { return };
        if w.get_slideshow() {
            self.slide_timer.stop();
            w.set_slideshow(false);
            self.toast("Slajdšou zaustavljen");
        } else {
            let secs = self.settings.borrow().slideshow_secs.max(1) as u64;
            let ctx = self.clone();
            self.slide_timer
                .start(TimerMode::Repeated, Duration::from_secs(secs), move || {
                    ctx.step(1)
                });
            w.set_slideshow(true);
            self.toast(&format!("Slajdšou: svake {secs} s"));
        }
    }

    // ---------------- fajl operacije ----------------

    fn open_dialog(self: &Rc<Self>) {
        let mut dlg = rfd::FileDialog::new().add_filter("Slike", loader::SUPPORTED_EXTENSIONS);
        if let Some(dir) = self
            .state
            .borrow()
            .current_path()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        {
            dlg = dlg.set_directory(dir);
        }
        if let Some(file) = dlg.pick_file() {
            self.open_path(&file);
        }
    }

    fn confirm_leave(self: &Rc<Self>) -> bool {
        if !self.cur.borrow().as_ref().is_some_and(Current::modified) {
            return true;
        }
        self.slide_timer.stop();
        if let Some(w) = self.win() {
            w.set_slideshow(false);
        }
        let answer = std::process::Command::new("zenity")
            .args([
                "--question", "--title=WaveView", "--default-cancel",
                "--text=Sačuvati izmene pre nastavka?",
                "--ok-label=Sačuvaj kao…", "--cancel-label=Odustani",
                "--extra-button=Odbaci izmene",
            ])
            .output();
        match answer {
            Ok(out) if String::from_utf8_lossy(&out.stdout).trim() == "Odbaci izmene" => true,
            Ok(out) => out.status.success() && self.save_as(),
            Err(_) => {
                self.toast("Zenity nije dostupan. Sačuvaj izmene sa Ctrl+S.");
                false
            }
        }
    }

    fn save_as(self: &Rc<Self>) -> bool {
        let (image, suggested, dir) = {
            let cur = self.cur.borrow();
            let Some(c) = cur.as_ref() else { return false };
            let (name, dir) = match &c.path {
                Some(p) => (file_name_of(p), p.parent().map(|d| d.to_path_buf())),
                None => (screenshot::default_file_name(), dirs::picture_dir()),
            };
            (c.image.clone(), name, dir)
        };
        let mut dlg = rfd::FileDialog::new()
            .set_file_name(&suggested)
            .add_filter("PNG", &["png"])
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("WebP", &["webp"])
            .add_filter("BMP", &["bmp"])
            .add_filter("TIFF", &["tif", "tiff"]);
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        let Some(path) = dlg.save_file() else { return false };
        match ops::save_image(&image, &path) {
            Ok(()) => {
                if let Some(c) = self.cur.borrow_mut().as_mut() {
                    c.saved = Arc::downgrade(&c.image);
                }
                self.cache.borrow_mut().remove(&path);
                self.refresh_status();
                self.toast(&format!("Sačuvano: {}", file_name_of(&path)));
                true
            }
            Err(e) => {
                self.toast(&format!("{e:#}"));
                false
            }
        }
    }

    fn copy_image(self: &Rc<Self>) {
        let image = match self.cur.borrow().as_ref() {
            Some(c) => c.image.clone(),
            None => return,
        };
        let mut cb = self.clipboard.borrow_mut();
        if cb.is_none() {
            *cb = arboard::Clipboard::new().ok();
        }
        let Some(clip) = cb.as_mut() else {
            drop(cb);
            self.toast("Klipbord nije dostupan");
            return;
        };
        let data = arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: std::borrow::Cow::Borrowed(image.as_raw()),
        };
        let ok = clip.set_image(data).is_ok();
        drop(cb);
        self.toast(if ok { "Kopirano u klipbord" } else { "Kopiranje nije uspelo" });
    }

    fn delete_current(self: &Rc<Self>) {
        let path = match self.cur.borrow().as_ref().and_then(|c| c.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if self.cur.borrow().as_ref().is_some_and(Current::modified) {
            self.toast("Pre brisanja sačuvaj izmene ili ih poništi.");
            return;
        }
        if let Err(e) = trash::delete(&path) {
            self.toast(&format!("Brisanje nije uspelo: {e}"));
            return;
        }
        self.state.borrow_mut().remove_current();
        self.cache.borrow_mut().remove(&path);
        self.rebuild_thumbs();
        self.toast(&format!("U korpi: {}", file_name_of(&path)));
        self.show_current();
    }

    fn rename_begin(self: &Rc<Self>) {
        let name = match self.cur.borrow().as_ref().and_then(|c| c.path.clone()) {
            Some(p) => file_name_of(&p),
            None => return,
        };
        if let Some(w) = self.win() {
            w.set_rename_text(name.into());
            w.set_rename_visible(true);
        }
    }

    fn rename_commit(self: &Rc<Self>, new_name: &str) {
        let new_name = new_name.trim();
        let Some(old) = self.cur.borrow().as_ref().and_then(|c| c.path.clone()) else {
            return;
        };
        if new_name.is_empty() || new_name.contains('/') || new_name == file_name_of(&old) {
            return;
        }
        // Bez ekstenzije → zadrži staru.
        let mut final_name = new_name.to_string();
        if Path::new(new_name).extension().is_none() {
            if let Some(ext) = old.extension() {
                final_name = format!("{new_name}.{}", ext.to_string_lossy());
            }
        }
        let new_path = old.with_file_name(&final_name);
        if new_path.exists() {
            self.toast("Fajl sa tim imenom već postoji");
            return;
        }
        if let Err(e) = std::fs::rename(&old, &new_path) {
            self.toast(&format!("Preimenovanje nije uspelo: {e}"));
            return;
        }
        let idx = {
            let mut s = self.state.borrow_mut();
            s.replace_current(new_path.clone());
            s.index
        };
        {
            let mut cache = self.cache.borrow_mut();
            if let Some(d) = cache.remove(&old) {
                cache.insert(new_path.clone(), d);
            }
        }
        if let Some(mut row) = self.thumbs.row_data(idx) {
            row.name = final_name.clone().into();
            self.thumbs.set_row_data(idx, row);
        }
        if let Some(c) = self.cur.borrow_mut().as_mut() {
            c.path = Some(new_path);
        }
        self.refresh_status();
        let (first, count) = self.viewport.get();
        self.request_thumbs(first, count);
        self.toast(&format!("Preimenovano u {final_name}"));
    }

    // ---------------- snimak ekrana ----------------

    fn open_screenshot_dialog(self: &Rc<Self>) {
        let s = self.settings.borrow();
        self.dialog
            .set_window_mode_enabled(screenshot::active_window_supported());
        self.dialog.set_note(
            if screenshot::is_wayland() {
                "Wayland: hvata se preko wlr-screencopy. Pokazivač miša zavisi od kompozitora; aktivni prozor nije dostupan."
            } else {
                "X11: pokazivač miša se ne hvata."
            }
            .into(),
        );
        self.dialog.set_delay(s.screenshot_delay);
        self.dialog.set_cursor(s.screenshot_cursor);
        drop(s);
        let _ = self.dialog.show();
    }

    /// mode: 0 = ceo ekran, 1 = oblast, 2 = aktivni prozor
    fn begin_capture(self: &Rc<Self>, mode: i32, delay_secs: i32, cursor: bool) {
        if !self.confirm_leave() {
            return;
        }
        self.pending_region.set(mode == 1);
        if self.main_visible.get() {
            if let Some(w) = self.win() {
                let _ = w.hide();
            }
        }
        // Prozori moraju stvarno da nestanu pre hvatanja (lximage-qt čeka 400 ms).
        let wait = Duration::from_millis((delay_secs.max(0) as u64 * 1000).max(400));
        let opts = screenshot::ShotOptions {
            target: if mode == 2 {
                screenshot::Target::ActiveWindow
            } else {
                screenshot::Target::FullScreen
            },
            cursor,
        };
        let tx = self.resp_tx.clone();
        self.capture_timer
            .start(TimerMode::SingleShot, wait, move || {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let r = screenshot::capture(opts).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Response::Shot(r));
                    wake();
                });
            });
    }

    fn show_main(self: &Rc<Self>) {
        if let Some(w) = self.win() {
            let _ = w.show();
            self.main_visible.set(true);
        }
    }

    fn on_shot(self: &Rc<Self>, res: Result<RgbaImage, String>) {
        match res {
            Err(e) => {
                eprintln!("Snimak ekrana: {e}");
                self.show_main();
                self.toast(&format!("Snimak nije uspeo: {e}"));
            }
            Ok(img) if self.pending_region.get() => {
                let ctx = self.clone();
                let done: Rc<dyn Fn(Option<RgbaImage>)> = Rc::new(move |res| match res {
                    Some(img) => ctx.finish_shot(img),
                    None => {
                        if ctx.cur.borrow().is_some() || !ctx.state.borrow().images.is_empty() {
                            ctx.show_main();
                        } else {
                            let _ = slint::quit_event_loop();
                        }
                    }
                });
                match pick_region(img, done) {
                    Ok(w) => *self.region.borrow_mut() = Some(w),
                    Err(e) => self.toast(&format!("{e:#}")),
                }
            }
            Ok(img) => self.finish_shot(img),
        }
    }

    fn finish_shot(self: &Rc<Self>, img: RgbaImage) {
        self.show_main();
        let (w, h) = (img.width(), img.height());
        let d = Rc::new(Decoded {
            image: Arc::new(img),
            frames: Vec::new(),
            exif: Vec::new(),
            file_size: 0,
            format: "snimak".into(),
        });
        self.state.borrow_mut().load_images(Vec::new(), 0);
        self.rebuild_thumbs();
        self.apply_decoded(None, d);
        if let Some(win) = self.win() {
            win.set_index_text("".into());
        }
        self.toast(&format!("Snimak {w} × {h}  •  Ctrl+S sačuva, Ctrl+C kopira"));
    }

    // ---------------- obrada odgovora iz pozadine ----------------

    fn drain(self: &Rc<Self>) {
        while let Ok(msg) = self.resp_rx.try_recv() {
            match msg {
                Response::Loaded {
                    path,
                    display,
                    result,
                } => {
                    self.prefetching.borrow_mut().remove(&path);
                    let is_current = self.state.borrow().current_path() == Some(&path);
                    match result {
                        Ok(d) => {
                            let d = Rc::new(d);
                            self.cache.borrow_mut().insert(path.clone(), d.clone());
                            let showing = self
                                .cur
                                .borrow()
                                .as_ref()
                                .and_then(|c| c.path.as_ref())
                                .map(|p| p == &path)
                                .unwrap_or(false);
                            if is_current && !showing {
                                self.apply_decoded(Some(path), d);
                            }
                        }
                        Err(e) => {
                            if display && is_current {
                                eprintln!("{e}");
                                self.clear_view();
                                if let Some(w) = self.win() {
                                    w.set_file_name(file_name_of(&path).into());
                                }
                                self.toast("Ne mogu da otvorim sliku");
                            }
                        }
                    }
                }
                Response::Thumb { gen, index, thumb } => {
                    if gen != self.thumb_gen.get() {
                        continue;
                    }
                    if let (Some(t), Some(mut row)) = (thumb, self.thumbs.row_data(index)) {
                        if let Some(img) = ops::from_raw_rgba(t.width, t.height, t.data) {
                            row.thumb = ops::to_slint(&img);
                            self.thumbs.set_row_data(index, row);
                        }
                    }
                }
                Response::Histogram(id, bins) => {
                    if id == self.histogram_id.get() {
                        *self.bins.borrow_mut() = Some(bins);
                        self.display_histogram();
                    }
                }
                Response::Shot(res) => self.on_shot(res),
            }
        }
    }

    fn save_settings(&self) {
        if let Some(w) = self.win() {
            let mut s = self.settings.borrow_mut();
            s.thumbs_pos = w.get_thumbs_pos();
            s.show_info = w.get_show_info();
            s.bg_mode = w.get_bg_mode();
        }
        self.settings.borrow().save();
    }

    fn quit(self: &Rc<Self>) {
        if !self.confirm_leave() {
            return;
        }
        self.save_settings();
        let _ = slint::quit_event_loop();
    }
}

// =====================================================================
//  Izbor oblasti (zajedničko za GUI i CLI)
// =====================================================================

fn pick_region(img: RgbaImage, on_done: Rc<dyn Fn(Option<RgbaImage>)>) -> Result<RegionWindow> {
    let w = RegionWindow::new()?;
    w.set_shot(ops::to_slint(&img));
    let img = Rc::new(img);

    {
        let on_done = on_done.clone();
        let weak = w.as_weak();
        let img = img.clone();
        w.on_selected(move |x, y, ww, hh| {
            let (iw, ih) = img.dimensions();
            let x = (x.max(0.0) as u32).min(iw.saturating_sub(1));
            let y = (y.max(0.0) as u32).min(ih.saturating_sub(1));
            let cw = (ww.round() as u32).clamp(1, iw - x);
            let ch = (hh.round() as u32).clamp(1, ih - y);
            let crop = image::imageops::crop_imm(&*img, x, y, cw, ch).to_image();
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
            on_done(Some(crop));
        });
    }
    {
        let on_done = on_done.clone();
        let weak = w.as_weak();
        w.on_cancelled(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
            on_done(None);
        });
    }
    {
        let on_done = on_done.clone();
        w.window().on_close_requested(move || {
            on_done(None);
            slint::CloseRequestResponse::HideWindow
        });
    }
    w.show()?;
    Ok(w)
}

// =====================================================================
//  Komandna linija
// =====================================================================

#[derive(Clone, Copy, PartialEq)]
enum ShotMode {
    Dialog,
    Full,
    Region,
    Window,
}

#[derive(Default)]
struct Cli {
    files: Vec<PathBuf>,
    shot: Option<ShotMode>,
    delay: Option<i32>,
    cursor: bool,
    save_dir: Option<PathBuf>,
    copy: bool,
}

const HELP: &str = "\
WaveView (Rust + Slint)

Upotreba:
  waveview [FAJL...]                 otvori sliku (i sve iz njenog foldera)
  waveview --screenshot [opcije]     dijalog za snimak ekrana
  waveview --screenshot-full         ceo ekran, odmah
  waveview --screenshot-region       ceo ekran pa izbor oblasti
  waveview --screenshot-window       aktivni prozor (samo X11)

Opcije za snimak:
  --delay N        sačekaj N sekundi
  --cursor         uključi pokazivač miša (gde je podržano)
  --save DIR       sačuvaj PNG u DIR i izađi (bez otvaranja prozora)
  --copy           kopiraj u klipbord i čekaj dok ga neko ne preuzme

  -h, --help       ova pomoć
  -V, --version    verzija
";

fn parse_cli() -> Cli {
    let mut cli = Cli::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("waveview {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--screenshot" => cli.shot = Some(ShotMode::Dialog),
            "--screenshot-full" => cli.shot = Some(ShotMode::Full),
            "--screenshot-region" => cli.shot = Some(ShotMode::Region),
            "--screenshot-window" => cli.shot = Some(ShotMode::Window),
            "--cursor" => cli.cursor = true,
            "--copy" => cli.copy = true,
            "--delay" => cli.delay = args.next().and_then(|v| v.parse().ok()),
            "--save" => cli.save_dir = args.next().map(PathBuf::from),
            s if s.starts_with("--") => eprintln!("Nepoznata opcija: {s}"),
            _ => cli.files.push(PathBuf::from(a)),
        }
    }
    cli
}

/// `--save DIR` / `--copy`: bez glavnog prozora (kao `cmdTopShotToDir` u lximage-qt).
fn run_headless(cli: &Cli) -> Result<()> {
    let mode = cli.shot.unwrap_or(ShotMode::Full);
    if let Some(d) = cli.delay.filter(|d| *d > 0) {
        std::thread::sleep(Duration::from_secs(d as u64));
    }
    let img = screenshot::capture(screenshot::ShotOptions {
        target: if mode == ShotMode::Window {
            screenshot::Target::ActiveWindow
        } else {
            screenshot::Target::FullScreen
        },
        cursor: cli.cursor,
    })?;

    let result: Rc<RefCell<Option<RgbaImage>>> = Rc::new(RefCell::new(None));
    let img = if mode == ShotMode::Region {
        let slot = result.clone();
        let done: Rc<dyn Fn(Option<RgbaImage>)> = Rc::new(move |r| {
            *slot.borrow_mut() = r;
            let _ = slint::quit_event_loop();
        });
        let _keep = pick_region(img, done)?;
        slint::run_event_loop_until_quit()?;
        match result.borrow_mut().take() {
            Some(i) => i,
            None => return Ok(()), // otkazano
        }
    } else {
        img
    };

    if let Some(dir) = &cli.save_dir {
        // Ako ciljni folder nije upisiv, vrati se na home (kao lximage-qt).
        let target = if std::fs::create_dir_all(dir).is_ok() {
            dir.clone()
        } else {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
        };
        let path = target.join(screenshot::default_file_name());
        ops::save_image(&img, &path)?;
        println!("{}", path.display());
    }
    if cli.copy {
        use arboard::SetExtLinux;
        let mut cb = arboard::Clipboard::new()?;
        cb.set().wait().image(arboard::ImageData {
            width: img.width() as usize,
            height: img.height() as usize,
            bytes: std::borrow::Cow::Borrowed(img.as_raw()),
        })?;
    }
    Ok(())
}

// =====================================================================
//  main
// =====================================================================

fn main() -> Result<()> {
    let cli = parse_cli();

    if cli.shot.is_some() && (cli.save_dir.is_some() || cli.copy) {
        return run_headless(&cli);
    }

    let win = ImageViewerWindow::new()?;
    let settings = Settings::load();
    win.set_thumbs_pos(settings.thumbs_pos);
    win.set_show_info(settings.show_info);
    win.set_bg_mode(settings.bg_mode);

    let (resp_tx, resp_rx) = mpsc::channel();
    let req_tx = spawn_loader(resp_tx.clone());

    let ctx = Rc::new(Ctx {
        win: win.as_weak(),
        state: RefCell::new(ViewerState::default()),
        settings: RefCell::new(settings),
        cache: RefCell::new(HashMap::new()),
        prefetching: RefCell::new(HashSet::new()),
        cur: RefCell::new(None),
        req_tx,
        histogram_tx: histogram_worker(resp_tx.clone()),
        histogram_id: Cell::new(0),
        bins: RefCell::new(None),
        thumb_tx: thumbnail_worker(resp_tx.clone()),
        resp_tx,
        resp_rx,
        thumbs: Rc::new(VecModel::default()),
        thumb_gen: Cell::new(0),
        viewport: Cell::new((0, 0)),
        loaded_range: Cell::new((0, 0)),
        exif_model: Rc::new(VecModel::default()),
        recent_model: Rc::new(VecModel::default()),
        anim_timer: Timer::default(),
        slide_timer: Timer::default(),
        toast_timer: Timer::default(),
        capture_timer: Timer::default(),
        clipboard: RefCell::new(None),
        dialog: ScreenshotDialog::new()?,
        region: RefCell::new(None),
        main_visible: Cell::new(false),
        pending_region: Cell::new(false),
        tool: RefCell::new(ToolState::default()),
    });

    win.set_thumbs(ModelRc::from(ctx.thumbs.clone()));
    win.set_exif(ModelRc::from(ctx.exif_model.clone()));
    win.set_recent(ModelRc::from(ctx.recent_model.clone()));
    ctx.refresh_recent();

    // Odgovori iz pozadinskih thread-ova stižu preko invoke_from_event_loop.
    {
        let ctx = ctx.clone();
        DRAIN.with(|d| *d.borrow_mut() = Some(Rc::new(move || ctx.drain())));
    }

    // ---------- callback-ovi glavnog prozora ----------
    macro_rules! on {
        ($setter:ident, |$ctx:ident $(, $a:ident)*| $body:expr) => {{
            let $ctx = ctx.clone();
            win.$setter(move |$($a),*| $body);
        }};
    }
    on!(on_thumb_range, |c, first, count| c.request_thumbs(first.max(0) as usize, count.max(0) as usize));
    on!(on_histogram_requested, |c| c.request_histogram());
    // X11 sends one DroppedFile per path. Batch the selection into one navigation list.
    {
        use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
        let pending = Rc::new(RefCell::new(Vec::new()));
        let timer = Timer::default();
        let weak = Rc::downgrade(&ctx);
        win.window().on_winit_window_event(move |_, event| {
            if let WindowEvent::DroppedFile(path) = event {
                pending.borrow_mut().push(path.clone());
                let paths = pending.clone();
                let weak = weak.clone();
                timer.start(TimerMode::SingleShot, Duration::from_millis(80), move || {
                    let Some(c) = weak.upgrade() else { return };
                    let mut files = std::mem::take(&mut *paths.borrow_mut());
                    files.retain(|p| p.is_file() && loader::is_supported(p));
                    match files.len() {
                        0 => c.toast("Prevuci podržanu sliku."),
                        1 => c.open_path(&files[0]),
                        _ if c.confirm_leave() => c.open_list(files, 0),
                        _ => (),
                    }
                });
            }
            EventResult::Propagate
        });
    }
    on!(on_open_file, |c| c.open_dialog());
    on!(on_open_recent, |c, i| {
        let p = c.settings.borrow().recent.get(i as usize).cloned();
        if let Some(p) = p {
            let p = PathBuf::from(p);
            if p.exists() {
                c.open_path(&p);
            } else {
                c.toast("Fajl više ne postoji");
            }
        }
    });
    on!(on_next_image, |c| c.step(1));
    on!(on_previous_image, |c| c.step(-1));
    on!(on_first_image, |c| c.show_index(0));
    on!(on_last_image, |c| {
        let n = c.state.borrow().len();
        if n > 0 {
            c.show_index(n - 1);
        }
    });
    on!(on_goto_image, |c, i| c.show_index(i.max(0) as usize));
    on!(on_rotate_left, |c| c.transform(ops::rotate_ccw, true));
    on!(on_rotate_right, |c| c.transform(ops::rotate_cw, true));
    on!(on_flip_h, |c| c.transform(ops::flip_h, false));
    on!(on_flip_v, |c| c.transform(ops::flip_v, false));
    on!(on_toggle_slideshow, |c| c.toggle_slideshow());
    on!(on_take_screenshot, |c| c.open_screenshot_dialog());
    on!(on_save_as, |c| { c.save_as(); });
    on!(on_copy_image, |c| c.copy_image());
    on!(on_delete_image, |c| c.delete_current());
    on!(on_rename_begin, |c| c.rename_begin());
    on!(on_rename_commit, |c, t| c.rename_commit(t.as_str()));
    on!(on_set_channel, |c, i| c.set_channel(i));
    on!(on_hover_pixel, |c, x, y| c.hover_pixel(x, y));
    on!(on_quit, |c| c.quit());
    on!(on_tool_event, |c, ph, x, y| c.tool_event(ph, x, y));
    on!(on_tool_changed, |c| {
        c.reset_tool(false);
        if c.win().map(|w| w.get_tool()) == Some(6) {
            std::thread::spawn(annotate::warm_fonts);
        }
    });
    on!(on_text_commit, |c, t, x, y| c.text_commit(t.as_str(), x, y));
    on!(on_apply_crop, |c| c.apply_crop());
    on!(on_undo, |c| c.undo());

    {
        let ctx = ctx.clone();
        win.window().on_close_requested(move || {
            ctx.quit();
            slint::CloseRequestResponse::KeepWindowShown
        });
    }

    // ---------- dijalog za snimak ----------
    {
        let c = ctx.clone();
        ctx.dialog.on_accepted(move |mode, delay, cursor| {
            let _ = c.dialog.hide();
            {
                let mut s = c.settings.borrow_mut();
                s.screenshot_delay = delay;
                s.screenshot_cursor = cursor;
            }
            c.begin_capture(mode, delay, cursor);
        });
    }
    {
        let c = ctx.clone();
        ctx.dialog.on_cancelled(move || {
            let _ = c.dialog.hide();
            if !c.main_visible.get() {
                let _ = slint::quit_event_loop();
            }
        });
    }
    {
        let c = ctx.clone();
        ctx.dialog.window().on_close_requested(move || {
            if !c.main_visible.get() {
                let _ = slint::quit_event_loop();
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    // ---------- start ----------
    match cli.shot {
        Some(mode) => {
            let delay = cli.delay.unwrap_or(0);
            match mode {
                ShotMode::Dialog => ctx.open_screenshot_dialog(),
                ShotMode::Full => ctx.begin_capture(0, delay, cli.cursor),
                ShotMode::Region => ctx.begin_capture(1, delay, cli.cursor),
                ShotMode::Window => ctx.begin_capture(2, delay, cli.cursor),
            }
        }
        None => {
            win.show()?;
            ctx.main_visible.set(true);
            match cli.files.len() {
                0 => {}
                1 => ctx.open_path(&cli.files[0]),
                _ => {
                    // Više fajlova (npr. izbor iz menadžera fajlova) → listaj baš njih.
                    let files: Vec<PathBuf> = cli
                        .files
                        .iter()
                        .filter(|p| p.is_file() && loader::is_supported(p))
                        .cloned()
                        .collect();
                    if !files.is_empty() {
                        ctx.open_list(files, 0);
                    }
                }
            }
        }
    }

    slint::run_event_loop_until_quit()?;
    ctx.save_settings();
    Ok(())
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn undo_tracks_saved_image_even_when_history_is_truncated() {
        let mut c = Current {
            path: None,
            image: Arc::new(RgbaImage::new(1, 1)),
            frames: Vec::new(),
            frame_idx: 0,
            format: String::new(),
            file_size: 0,
            saved: Default::default(),
            history: Vec::new(),
        };
        assert!(c.modified());
        c.saved = Arc::downgrade(&c.image);
        assert!(!c.modified());
        for _ in 0..21 {
            c.history.push(std::mem::replace(&mut c.image, Arc::new(RgbaImage::new(1, 1))));
        }
        c.history.remove(0);
        c.saved = Arc::downgrade(&c.image);
        c.image = c.history.pop().unwrap();
        assert!(c.modified());
        while let Some(prev) = c.history.pop() {
            c.image = prev;
        }
        assert!(c.modified());
    }
}
