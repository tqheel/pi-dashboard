//! Animated RainViewer radar over an OpenStreetMap base map.
//!
//! RainViewer has no tiles above zoom 7: it answers with a "Zoom Level Not Supported"
//! picture. A 512px radar tile at zoom 7 covers exactly 2x2 base tiles of 256px at zoom 8.
use crate::http;
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};
use serde::Deserialize;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::time::Duration;

const BASE_ZOOM: i32 = 8;
const BASE_SIZE: f64 = 256.0;
const RADAR_ZOOM: i32 = 7;
const RADAR_SIZE: f64 = 512.0;
const MAX_FRAMES: usize = 10;

#[derive(Clone, Debug, Deserialize)]
pub struct Frame {
    time: i64,
    path: String,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Tile {
    /// Radar frame path, or `None` for the base map.
    frame: Option<String>,
    x: i32,
    y: i32,
}

type FrameHandler = Box<dyn Fn(usize, usize, i64)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Radar {
        pub(super) session: OnceCell<soup::Session>,
        pub(super) center: Cell<Option<(f64, f64)>>,
        pub(super) host: RefCell<String>,
        pub(super) frames: RefCell<Vec<Frame>>,
        pub(super) current: Cell<usize>,
        pub(super) playing: Cell<bool>,
        pub(super) dark: Cell<bool>,
        /// `None` while a tile is loading or after it failed.
        pub(super) tiles: RefCell<HashMap<Tile, Option<gdk::Texture>>>,
        pub(super) on_frame: RefCell<Option<FrameHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Radar {
        const NAME: &'static str = "DashboardRadar";
        type Type = super::Radar;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Radar {}

    impl WidgetImpl for Radar {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (f64::from(widget.width()), f64::from(widget.height()));
            let Some((lat, lon)) = self.center.get() else {
                return;
            };
            let (cx, cy) = project(lat, lon);
            let origin = ((cx - w / 2.0).round(), (cy - h / 2.0).round());

            if self.dark.get() {
                let (matrix, offset) = darken();
                snapshot.push_color_matrix(&matrix, &offset);
            }
            for (x, y) in cover(origin, (w, h), BASE_SIZE) {
                widget.draw_tile(snapshot, Tile { frame: None, x, y }, origin, BASE_SIZE);
            }
            if self.dark.get() {
                snapshot.pop();
            }
            if let Some(frame) = self.frames.borrow().get(self.current.get()) {
                snapshot.push_opacity(0.65);
                for (x, y) in cover(origin, (w, h), RADAR_SIZE) {
                    let tile = Tile { frame: Some(frame.path.clone()), x, y };
                    widget.draw_tile(snapshot, tile, origin, RADAR_SIZE);
                }
                snapshot.pop();
            }
            for (size, color) in [(14.0, "#ffffff"), (10.0, "#dc2626")] {
                let half = size / 2.0;
                let rect = graphene::Rect::new(
                    w as f32 / 2.0 - half,
                    h as f32 / 2.0 - half,
                    size,
                    size,
                );
                snapshot.push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(rect, half));
                snapshot.append_color(&gdk::RGBA::parse(color).unwrap(), &rect);
                snapshot.pop();
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.obj().load_tiles();
        }
    }
}

glib::wrapper! {
    pub struct Radar(ObjectSubclass<imp::Radar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Swaps light for dark while keeping hues: `out = STRENGTH * (1 + in - 2 * luma(in))`.
fn darken() -> (graphene::Matrix, graphene::Vec4) {
    const STRENGTH: f32 = 0.7;
    const LUMA: [f32; 3] = [0.213, 0.715, 0.072];
    // Row i holds what input channel i adds to each output channel.
    let mut m = [0.0; 16];
    for i in 0..3 {
        for j in 0..3 {
            m[i * 4 + j] = STRENGTH * (if i == j { 1.0 } else { 0.0 } - 2.0 * LUMA[i]);
        }
    }
    m[15] = 1.0;
    (graphene::Matrix::from_float(m), graphene::Vec4::new(STRENGTH, STRENGTH, STRENGTH, 0.0))
}

/// Web Mercator position in pixels at the base zoom.
fn project(lat: f64, lon: f64) -> (f64, f64) {
    let world = BASE_SIZE * f64::from(1 << BASE_ZOOM);
    let lat = lat.to_radians();
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0;
    ((lon + 180.0) / 360.0 * world, y * world)
}

/// Tiles of the given size needed to fill a view whose top left corner is `origin`.
fn cover(origin: (f64, f64), view: (f64, f64), size: f64) -> Vec<(i32, i32)> {
    let count = (BASE_SIZE * f64::from(1 << BASE_ZOOM) / size) as i32;
    let range = |start: f64, length: f64| {
        let first = (start / size).floor() as i32;
        let last = ((start + length) / size).ceil() as i32;
        first.max(0)..last.min(count)
    };
    range(origin.1, view.1)
        .flat_map(|y| range(origin.0, view.0).map(move |x| (x, y)))
        .collect()
}

impl Radar {
    pub fn new(session: &soup::Session) -> Self {
        let radar: Self = glib::Object::new();
        let _ = radar.imp().session.set(session.clone());
        radar.imp().playing.set(true);
        radar.set_overflow(gtk::Overflow::Hidden);

        let weak = radar.downgrade();
        glib::spawn_future_local(async move {
            loop {
                let Some(radar) = weak.upgrade() else { return };
                let imp = radar.imp();
                let count = imp.frames.borrow().len();
                if imp.playing.get() && count > 1 && radar.is_mapped() {
                    radar.show_frame((imp.current.get() + 1) % count);
                }
                // Pause on the newest frame before looping.
                let newest = imp.current.get() + 1 >= count;
                drop(radar);
                glib::timeout_future(Duration::from_millis(if newest { 2000 } else { 500 })).await;
            }
        });
        radar
    }

    /// Called with (frame index, frame count, unix time) whenever the shown frame changes.
    pub fn connect_frame(&self, handler: impl Fn(usize, usize, i64) + 'static) {
        self.imp().on_frame.replace(Some(Box::new(handler)));
    }

    pub fn set_center(&self, lat: f64, lon: f64) {
        if self.imp().center.replace(Some((lat, lon))) != Some((lat, lon)) {
            self.load_tiles();
            self.queue_draw();
        }
    }

    pub fn set_dark(&self) {
        self.imp().dark.set(true);
    }

    pub fn is_playing(&self) -> bool {
        self.imp().playing.get()
    }

    pub fn set_playing(&self, playing: bool) {
        self.imp().playing.set(playing);
    }

    pub fn show_frame(&self, index: usize) {
        let imp = self.imp();
        let (count, time) = {
            let frames = imp.frames.borrow();
            let Some(frame) = frames.get(index) else { return };
            (frames.len(), frame.time)
        };
        imp.current.set(index);
        self.queue_draw();
        if let Some(handler) = &*imp.on_frame.borrow() {
            handler(index, count, time);
        }
    }

    pub async fn refresh(&self) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Maps {
            host: String,
            radar: Frames,
        }
        #[derive(Deserialize)]
        struct Frames {
            past: Vec<Frame>,
            #[serde(default)]
            nowcast: Vec<Frame>,
        }
        let imp = self.imp();
        let session = imp.session.get().unwrap();
        let maps: Maps =
            http::get_json(session, "https://api.rainviewer.com/public/weather-maps.json").await?;
        let mut frames = maps.radar.past;
        frames.drain(..frames.len().saturating_sub(MAX_FRAMES));
        frames.extend(maps.radar.nowcast);

        // Forget old frames, and tiles that failed so that they are tried again.
        imp.tiles.borrow_mut().retain(|tile, texture| {
            texture.is_some()
                && tile.frame.as_ref().is_none_or(|path| frames.iter().any(|f| f.path == *path))
        });
        let newest = frames.len().saturating_sub(1);
        imp.host.replace(maps.host);
        imp.frames.replace(frames);
        self.load_tiles();
        self.show_frame(newest);
        Ok(())
    }

    fn load_tiles(&self) {
        let imp = self.imp();
        let (w, h) = (f64::from(self.width()), f64::from(self.height()));
        let Some((lat, lon)) = imp.center.get() else { return };
        if w < 1.0 || h < 1.0 {
            return;
        }
        let (cx, cy) = project(lat, lon);
        let origin = ((cx - w / 2.0).round(), (cy - h / 2.0).round());
        let mut wanted: Vec<Tile> = cover(origin, (w, h), BASE_SIZE)
            .into_iter()
            .map(|(x, y)| Tile { frame: None, x, y })
            .collect();
        // Newest frame first, since that is the one on screen.
        for frame in imp.frames.borrow().iter().rev() {
            wanted.extend(
                cover(origin, (w, h), RADAR_SIZE)
                    .into_iter()
                    .map(|(x, y)| Tile { frame: Some(frame.path.clone()), x, y }),
            );
        }
        for tile in wanted {
            if imp.tiles.borrow().contains_key(&tile) {
                continue;
            }
            imp.tiles.borrow_mut().insert(tile.clone(), None);
            let (x, y) = (tile.x, tile.y);
            let url = match &tile.frame {
                None => format!("https://tile.openstreetmap.org/{BASE_ZOOM}/{x}/{y}.png"),
                Some(path) => {
                    format!("{}{path}/512/{RADAR_ZOOM}/{x}/{y}/2/1_1.png", imp.host.borrow())
                }
            };
            let session = imp.session.get().unwrap().clone();
            let weak = self.downgrade();
            glib::spawn_future_local(async move {
                let texture = match http::get(&session, &url).await {
                    Ok(body) => gdk::Texture::from_bytes(&body).ok(),
                    Err(e) => {
                        eprintln!("radar: {e}");
                        None
                    }
                };
                if let Some(radar) = weak.upgrade() {
                    // The frame may have been dropped while this was loading.
                    if let Some(slot) = radar.imp().tiles.borrow_mut().get_mut(&tile) {
                        *slot = texture;
                    }
                    radar.queue_draw();
                }
            });
        }
    }

    fn draw_tile(&self, snapshot: &gtk::Snapshot, tile: Tile, origin: (f64, f64), size: f64) {
        if let Some(Some(texture)) = self.imp().tiles.borrow().get(&tile) {
            let rect = graphene::Rect::new(
                (f64::from(tile.x) * size - origin.0) as f32,
                (f64::from(tile.y) * size - origin.1) as f32,
                size as f32,
                size as f32,
            );
            snapshot.append_texture(texture, &rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_to_known_tile() {
        // Denver is in OpenStreetMap tile 8/53/97.
        let (x, y) = project(39.74, -104.99);
        assert_eq!(((x / BASE_SIZE) as i32, (y / BASE_SIZE) as i32), (53, 97));
    }

    #[test]
    fn radar_tiles_line_up_with_base_tiles() {
        assert_eq!(RADAR_SIZE / BASE_SIZE, f64::from(1 << (BASE_ZOOM - RADAR_ZOOM)));
        assert_eq!(cover((0.0, 0.0), (512.0, 256.0), BASE_SIZE), [(0, 0), (1, 0)]);
        assert_eq!(cover((500.0, 0.0), (24.0, 10.0), RADAR_SIZE), [(0, 0), (1, 0)]);
    }
}
