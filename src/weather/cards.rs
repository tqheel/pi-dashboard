//! The detail cards: a label, a small drawing, a value and a note.
use super::data::{self, Weather};
use gtk::{cairo, prelude::*};
use std::f64::consts::{PI, TAU};

type Draw = Box<dyn Fn(&cairo::Context, f64, f64)>;

pub struct Card {
    pub root: gtk::Box,
    art: gtk::DrawingArea,
    value: gtk::Label,
    note: gtk::Label,
}

impl Card {
    fn new(title: &str) -> Self {
        let label = |text: &str, class: &str| {
            gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes([class])
                .build()
        };
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("card");
        let art = gtk::DrawingArea::builder().content_height(62).vexpand(true).build();
        let (value, note) = (label("–", "value"), label("", "note"));
        root.append(&label(title, "title"));
        root.append(&art);
        root.append(&value);
        root.append(&note);
        Self { root, art, value, note }
    }

    fn set(&self, value: Option<String>, note: String, draw: Draw) {
        let known = value.is_some();
        self.value.set_label(value.as_deref().unwrap_or("–"));
        self.note.set_label(if known { &note } else { "Not reported" });
        self.art.set_draw_func(move |_, cr, w, h| {
            if known {
                draw(cr, f64::from(w), f64::from(h));
            }
        });
    }
}

pub struct Cards([Card; 6]);

impl Cards {
    pub fn new() -> Self {
        Self(
            ["Feels like", "Wind", "Humidity", "Precipitation", "Visibility", "Pressure"]
                .map(Card::new),
        )
    }

    pub fn iter(&self) -> impl Iterator<Item = &Card> {
        self.0.iter()
    }

    pub fn update(&self, w: &Weather) {
        let [feels, wind, humidity, rain, visibility, pressure] = &self.0;

        let feels_like = w.feels_like;
        let difference = feels_like.zip(w.temperature).map_or(0.0, |(f, t)| f - t);
        let note = match difference {
            d if d < -3.0 => "Colder because of wind",
            d if d > 3.0 => "Warmer because of humidity",
            _ => "Similar to actual",
        };
        feels.set(
            feels_like.map(|f| format!("{f:.0}°")),
            note.into(),
            // Position on a 0 to 110 °F scale.
            Box::new(move |cr, w, h| {
                let at = (feels_like.unwrap_or(0.0) / 110.0).clamp(0.0, 1.0);
                let stops = [
                    (0.0, (0.38, 0.65, 0.98)),
                    (0.5, (0.13, 0.77, 0.37)),
                    (0.75, (0.92, 0.70, 0.03)),
                    (1.0, (0.94, 0.27, 0.27)),
                ];
                bar(cr, w, h, 1.0, &stops);
                circle(cr, w * at.clamp(0.04, 0.96), h / 2.0, 8.0, (1.0, 1.0, 1.0));
            }),
        );

        let (speed, from) = (w.wind.unwrap_or(0.0), w.wind_from);
        let mut note = from.filter(|_| speed >= 1.0).map_or("Calm".into(), |d| {
            format!("From {}", data::compass(d))
        });
        if let Some(gust) = w.gust {
            note = format!("{note}, gusts {gust:.0}");
        }
        wind.set(
            w.wind.map(|s| format!("{s:.0} mph")),
            note,
            Box::new(move |cr, w, h| compass_rose(cr, w, h, speed, from)),
        );

        let percent = w.humidity.unwrap_or(0.0) / 100.0;
        humidity.set(
            w.humidity.map(|h| format!("{h:.0}%")),
            w.dewpoint.map_or(String::new(), |d| format!("Dew point {d:.0}°")),
            Box::new(move |cr, w, h| bar(cr, w, h, percent, &BLUES)),
        );

        // The first two periods cover roughly the next 24 hours.
        let chance = w
            .forecast
            .iter()
            .take(2)
            .filter_map(|p| p.rain_chance())
            .reduce(f64::max);
        let fraction = chance.unwrap_or(0.0) / 100.0;
        rain.set(
            chance.map(|c| format!("{c:.0}%")),
            "Chance in next 24h".into(),
            Box::new(move |cr, w, h| ring(cr, w, h, fraction)),
        );

        let miles = w.visibility.unwrap_or(0.0);
        let note = match miles {
            m if m < 3.0 => "Poor",
            m if m < 6.0 => "Moderate",
            m if m < 9.5 => "Good",
            _ => "Excellent",
        };
        visibility.set(
            w.visibility.map(|m| format!("{m:.0} mi")),
            note.into(),
            Box::new(move |cr, w, h| bar(cr, w, h, miles / 10.0, &GREENS)),
        );

        let note = match data::pressure_change(&w.pressure) {
            Some(c) if c >= 0.03 => format!("Rising ↑ {c:+.2} in 3h"),
            Some(c) if c <= -0.03 => format!("Falling ↓ {c:+.2} in 3h"),
            Some(_) => "Steady".into(),
            None => "inHg".into(),
        };
        let history = w.pressure.clone();
        pressure.set(
            history.last().map(|(_, p)| format!("{p:.2} in")),
            note,
            Box::new(move |cr, w, h| line_chart(cr, w, h, &history)),
        );
    }
}

type Rgb = (f64, f64, f64);
const BLUES: [(f64, Rgb); 2] = [(0.0, (0.38, 0.65, 0.98)), (1.0, (0.40, 0.91, 0.98))];
const GREENS: [(f64, Rgb); 2] = [(0.0, (0.13, 0.77, 0.37)), (1.0, (0.23, 0.51, 0.96))];

// Cairo only fails here if the surface itself is broken, and then there is nothing to draw on.

fn circle(cr: &cairo::Context, x: f64, y: f64, radius: f64, (r, g, b): Rgb) {
    cr.set_source_rgb(r, g, b);
    cr.arc(x, y, radius, 0.0, TAU);
    let _ = cr.fill();
}

fn bar(cr: &cairo::Context, w: f64, h: f64, fraction: f64, stops: &[(f64, Rgb)]) {
    const THICK: f64 = 12.0;
    let half = THICK / 2.0;
    let line = |to: f64| {
        cr.move_to(half, h / 2.0);
        cr.line_to(to.max(half), h / 2.0);
        let _ = cr.stroke();
    };
    cr.set_line_width(THICK);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.2);
    line(w - half);
    if fraction > 0.0 {
        let gradient = cairo::LinearGradient::new(0.0, 0.0, w, 0.0);
        for (at, (r, g, b)) in stops {
            gradient.add_color_stop_rgb(*at, *r, *g, *b);
        }
        let _ = cr.set_source(&gradient);
        line(half + (w - THICK) * fraction.min(1.0));
    }
}

fn ring(cr: &cairo::Context, w: f64, h: f64, fraction: f64) {
    let radius = h.min(w) / 2.0 - 6.0;
    if radius <= 0.0 {
        return;
    }
    cr.set_line_width(9.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.2);
    cr.arc(w / 2.0, h / 2.0, radius, 0.0, TAU);
    let _ = cr.stroke();
    if fraction > 0.0 {
        cr.set_source_rgb(0.30, 0.84, 0.88);
        cr.arc(w / 2.0, h / 2.0, radius, -PI / 2.0, -PI / 2.0 + TAU * fraction.min(1.0));
        let _ = cr.stroke();
    }
}

fn compass_rose(cr: &cairo::Context, w: f64, h: f64, speed: f64, from: Option<f64>) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let radius = h.min(w) / 2.0 - 12.0;
    if radius <= 0.0 {
        return;
    }
    cr.set_line_width(2.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.35);
    cr.arc(cx, cy, radius, 0.0, TAU);
    let _ = cr.stroke();

    cr.set_source_rgba(1.0, 1.0, 1.0, 0.85);
    cr.set_font_size(10.0);
    for (name, dx, dy) in [("N", 0.0, -1.0), ("E", 1.0, 0.0), ("S", 0.0, 1.0), ("W", -1.0, 0.0)] {
        if let Ok(e) = cr.text_extents(name) {
            cr.move_to(
                cx + dx * (radius + 7.0) - e.width() / 2.0 - e.x_bearing(),
                cy + dy * (radius + 7.0) - e.height() / 2.0 - e.y_bearing(),
            );
            let _ = cr.show_text(name);
        }
    }

    // As in the web widget, the needle points to where the wind comes from.
    let Some(degrees) = from.filter(|_| speed >= 1.0) else { return };
    let (r, g, b) = match speed {
        s if s > 20.0 => (0.98, 0.45, 0.09),
        s if s > 10.0 => (0.92, 0.70, 0.03),
        _ => (0.13, 0.77, 0.37),
    };
    cr.set_source_rgb(r, g, b);
    cr.translate(cx, cy);
    cr.rotate(degrees.to_radians());
    let tip = radius * 0.85;
    cr.set_line_width(3.0);
    cr.move_to(0.0, tip * 0.6);
    cr.line_to(0.0, -tip * 0.6);
    let _ = cr.stroke();
    cr.move_to(0.0, -tip);
    cr.line_to(-5.0, -tip * 0.5);
    cr.line_to(5.0, -tip * 0.5);
    cr.close_path();
    let _ = cr.fill();
}

fn line_chart(cr: &cairo::Context, w: f64, h: f64, points: &[(i64, f64)]) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
    let seconds = (last.0 - first.0) as f64;
    if seconds <= 0.0 {
        return;
    }
    let low = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let high = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    // Never zoom in past 0.1 inHg, so that steady pressure looks steady.
    let range = (high - low).max(0.1);
    let middle = (high + low) / 2.0;
    let place = |p: &(i64, f64)| {
        (
            6.0 + (p.0 - first.0) as f64 / seconds * (w - 12.0),
            h / 2.0 - (p.1 - middle) / range * (h - 16.0),
        )
    };
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.85);
    cr.set_line_width(2.0);
    cr.set_line_join(cairo::LineJoin::Round);
    for (x, y) in points.iter().map(place) {
        cr.line_to(x, y);
    }
    let _ = cr.stroke();
    let (x, y) = place(last);
    circle(cr, x, y, 4.0, BLUES[1].1);
}
