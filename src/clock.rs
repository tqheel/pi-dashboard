//! Native clock tile: block-font time and date over Matrix rain, drawn with GSK.
use crate::{facts, font, http};
use gtk::{gdk, glib, graphene, pango, prelude::*, subclass::prelude::*};
use std::cell::RefCell;
use std::time::{Duration, Instant};

const CELL_W: f32 = 14.0;
const CELL_H: f32 = 18.0;
const CHARS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz!@#$%^&*()_+-=[]{}|;:,.<>?";

struct Drop {
    column: usize,
    head: f32,
    speed: f32,
    length: usize,
    glyph: usize,
}

#[derive(Default)]
struct State {
    drops: Vec<Drop>,
    size: (usize, usize),
    glyphs: Vec<pango::Layout>,
    fun_facts: bool,
    fact: Option<Fact>,
}

/// Every fact gets a new colour and place, so that nothing bright stays in one spot.
struct Fact {
    text: String,
    since: Instant,
    color: usize,
    /// Position within the free area, from 0 to 1.
    place: (f32, f32),
}

// Kept apart from the white time, cyan date and green rain.
const FACT_COLORS: [&str; 6] = ["#ffe64d", "#ff9f43", "#ff7eb6", "#b79cff", "#ff7a6b", "#7ea6ff"];
const FACT_WIDTH: f32 = 0.7; // of the tile

impl Fact {
    fn new(text: String, previous: Option<&Fact>) -> Self {
        // Step to any colour but the previous one.
        let count = FACT_COLORS.len() as i32;
        let color = previous.map_or(0, |p| p.color as i32) + glib::random_int_range(1, count);
        let random = || glib::random_double() as f32;
        Self {
            text,
            since: Instant::now(),
            color: (color % count) as usize,
            place: (random(), random()),
        }
    }
}

const TYPING_SPEED: f32 = 20.0; // characters per second
const FACT_SECONDS: i64 = 5 * 60;

fn new_drop(columns: usize, rows: usize, on_screen: bool) -> Drop {
    let top = if on_screen { rows as i32 } else { 0 };
    Drop {
        column: glib::random_int_range(0, columns as i32) as usize,
        head: glib::random_int_range(-(rows as i32), top + 1) as f32,
        speed: glib::random_double_range(7.0, 16.0) as f32,
        length: glib::random_int_range(5, 16) as usize,
        glyph: glib::random_int_range(0, CHARS.len() as i32) as usize,
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Clock {
        pub(super) state: RefCell<State>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Clock {
        const NAME: &'static str = "DashboardClock";
        type Type = super::Clock;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Clock {}

    impl WidgetImpl for Clock {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            let black = gdk::RGBA::new(0.0, 0.0, 0.0, 1.0);
            snapshot.append_color(&black, &graphene::Rect::new(0.0, 0.0, w, h));

            let mut state = self.state.borrow_mut();
            if state.glyphs.is_empty() {
                let font = pango::FontDescription::from_string("Monospace Bold 11");
                state.glyphs = CHARS
                    .chars()
                    .map(|c| {
                        let layout = widget.create_pango_layout(Some(c.to_string().as_str()));
                        layout.set_font_description(Some(&font));
                        layout
                    })
                    .collect();
            }

            let rows = state.size.1 as i32;
            for d in &state.drops {
                for i in 0..d.length {
                    let row = d.head as i32 - i as i32;
                    if row < 0 || row >= rows {
                        continue;
                    }
                    let fade = 1.0 - i as f32 / d.length as f32;
                    let color = gdk::RGBA::new(0.0, 0.25 + 0.65 * fade, 0.1, fade);
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(
                        d.column as f32 * CELL_W,
                        row as f32 * CELL_H,
                    ));
                    snapshot.append_layout(&state.glyphs[(d.glyph + i) % CHARS.len()], &color);
                    snapshot.restore();
                }
            }

            let Ok(now) = glib::DateTime::now_local() else {
                return;
            };
            let format = |f: &str| now.format(f).map(|s| s.to_string()).unwrap_or_default();
            // The colons blink once a second.
            let mut time = format("%H:%M:%S");
            if now.microsecond() >= 500_000 {
                time = time.replace(':', ";");
            }
            let white = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
            let cyan = gdk::RGBA::new(0.3, 0.95, 1.0, 1.0);
            let date = format("%a, %b %d, %Y");
            if !state.fun_facts {
                let time_h = draw_block(snapshot, &time, &white, w, h * 0.30, h * 0.25);
                draw_block(snapshot, &date, &cyan, w, h * 0.36 + time_h, h * 0.12);
                return;
            }

            let mut y = h * 0.12;
            y += draw_block(snapshot, &time, &white, w, y, h * 0.22) + h * 0.06;
            y += draw_block(snapshot, &date, &cyan, w, y, h * 0.10) + h * 0.05;
            let Some(fact) = &state.fact else {
                return;
            };
            let color = gdk::RGBA::parse(FACT_COLORS[fact.color]).unwrap();
            let width = w * FACT_WIDTH;
            let layout = widget.create_pango_layout(Some(fact.text.as_str()));
            let mut font = pango::FontDescription::from_string("Monospace Bold");
            font.set_size((h / 45.0).clamp(11.0, 24.0) as i32 * pango::SCALE);
            layout.set_font_description(Some(&font));
            layout.set_width(width as i32 * pango::SCALE);
            layout.set_wrap(pango::WrapMode::WordChar);
            layout.set_alignment(pango::Alignment::Center);

            // Room for the whole fact, so that it does not move while it is typed out.
            let (header_h, gap) = (h * 0.05, h * 0.02);
            let height = header_h + gap + layout.pixel_size().1 as f32;
            let left = w * 0.03 + fact.place.0 * (w * 0.94 - width);
            let top = y + fact.place.1 * (h * 0.97 - height - y).max(0.0);

            let shown = (fact.since.elapsed().as_secs_f32() * TYPING_SPEED) as usize;
            let typed: String = fact.text.chars().take(shown).collect();
            layout.set_text(&typed);
            let text_h = layout.pixel_size().1 as f32;

            snapshot.save();
            snapshot.translate(&graphene::Point::new(left, top));
            // A dim backing keeps the text readable over the rain.
            snapshot.append_color(
                &gdk::RGBA::new(0.0, 0.0, 0.0, 0.75),
                &graphene::Rect::new(-6.0, -6.0, width + 12.0, header_h + gap + text_h + 12.0),
            );
            draw_block(snapshot, "Fun Fact:", &color, width, 0.0, header_h);
            snapshot.translate(&graphene::Point::new(0.0, header_h + gap));
            snapshot.append_layout(&layout, &color);
            snapshot.restore();
        }
    }
}

/// Draws `text` centred in the block font and returns its height.
/// A ';' is a hidden colon: it takes the same room but draws nothing.
fn draw_block(
    snapshot: &gtk::Snapshot,
    text: &str,
    color: &gdk::RGBA,
    width: f32,
    top: f32,
    max_height: f32,
) -> f32 {
    let glyphs: Vec<_> = text
        .chars()
        .filter_map(|c| {
            let lookup = if c == ';' { ':' } else { c };
            font::glyph(lookup).map(|rows| (rows, c != ';'))
        })
        .collect();
    let columns: usize = glyphs.iter().map(|(g, _)| g[0].len() + 1).sum();
    if columns == 0 {
        return 0.0;
    }
    let cell = (width * 0.94 / columns as f32).min(max_height / 5.0);
    let mut x = (width - cell * columns as f32) / 2.0;
    for (rows, visible) in glyphs {
        if visible {
            for (r, line) in rows.iter().enumerate() {
                for (c, ch) in line.chars().enumerate() {
                    if ch == '#' {
                        let rect = graphene::Rect::new(
                            x + c as f32 * cell,
                            top + r as f32 * cell,
                            cell * 0.9,
                            cell * 0.9,
                        );
                        snapshot.append_color(color, &rect);
                    }
                }
            }
        }
        x += cell * (rows[0].len() + 1) as f32;
    }
    cell * 5.0
}

glib::wrapper! {
    pub struct Clock(ObjectSubclass<imp::Clock>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Clock {
    pub fn new(fps: u32, fun_facts: bool) -> Self {
        let clock: Self = glib::Object::new();
        clock.imp().state.borrow_mut().fun_facts = fun_facts;
        if fun_facts {
            clock.schedule_facts();
        }
        clock.set_overflow(gtk::Overflow::Hidden);
        let weak = clock.downgrade();
        let mut last = Instant::now();
        let interval = Duration::from_millis(1000 / u64::from(fps.clamp(1, 60)));
        glib::timeout_add_local(interval, move || {
            let Some(clock) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let dt = last.elapsed().as_secs_f32().min(0.25);
            last = Instant::now();
            if clock.is_mapped() {
                clock.advance(dt);
                clock.queue_draw();
            }
            glib::ControlFlow::Continue
        });
        clock
    }

    /// Fetches a fact now, then at every 5-minute mark of the clock.
    fn schedule_facts(&self) {
        let session = http::session();
        let weak = self.downgrade();
        let mut last_period = None;
        let mut check = move || {
            let Some(clock) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let period = glib::real_time() / 1_000_000 / FACT_SECONDS;
            if last_period != Some(period) {
                last_period = Some(period);
                let weak = clock.downgrade();
                let session = session.clone();
                glib::spawn_future_local(async move {
                    let fact = facts::fetch(&session).await;
                    if let Some(clock) = weak.upgrade() {
                        let mut state = clock.imp().state.borrow_mut();
                        state.fact = Some(Fact::new(fact, state.fact.as_ref()));
                    }
                });
            }
            glib::ControlFlow::Continue
        };
        check();
        glib::timeout_add_seconds_local(1, check);
    }

    fn advance(&self, dt: f32) {
        let columns = (self.width() as f32 / CELL_W) as usize;
        let rows = (self.height() as f32 / CELL_H).ceil() as usize;
        if columns == 0 || rows == 0 {
            return;
        }
        let mut state = self.imp().state.borrow_mut();
        if state.size != (columns, rows) {
            state.size = (columns, rows);
            state.drops = (0..columns).map(|_| new_drop(columns, rows, true)).collect();
        }
        for d in &mut state.drops {
            d.head += d.speed * dt;
            if d.head - d.length as f32 > rows as f32 {
                *d = new_drop(columns, rows, false);
            }
        }
    }
}
