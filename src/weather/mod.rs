//! Native weather tile, ported from the weather-widget web app.
mod cards;
mod data;
mod radar;

use crate::http;
use cards::Cards;
use data::Weather;
pub use data::Location;
use gtk::{glib, pango, prelude::*};
use radar::Radar;
use std::cell::RefCell;
use std::rc::Rc;

pub const CSS: &str = include_str!("style.css");
const RADAR_REFRESH_SECONDS: u32 = 5 * 60;
const RETRY_SECONDS: u32 = 60;

pub struct WeatherTile {
    pub root: gtk::ScrolledWindow,
    session: soup::Session,
    location: RefCell<Option<Location>>,
    temperature: gtk::Label,
    place: gtk::Label,
    conditions: gtk::Label,
    status: gtk::Label,
    cards: Cards,
    radar: Radar,
    forecast: gtk::Box,
}

fn label(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes([class])
        .build()
}

impl WeatherTile {
    /// Without a location, one is looked up from the public IP address.
    pub fn new(location: Option<Location>, refresh_minutes: u32, dark: bool) -> Rc<Self> {
        let session = http::session();
        let tile = Rc::new(Self {
            root: gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .css_classes(["weather"])
                .build(),
            location: RefCell::new(location),
            temperature: label("temperature"),
            place: label("place"),
            conditions: label("conditions"),
            status: label("status"),
            cards: Cards::new(),
            radar: Radar::new(&session),
            forecast: gtk::Box::builder().spacing(6).homogeneous(true).build(),
            session,
        });
        if dark {
            tile.root.add_css_class("dark");
            tile.radar.set_dark();
        }
        tile.build();
        tile.status.set_label("Loading…");

        let refresh = u32::max(refresh_minutes, 1).saturating_mul(60);
        let this = tile.clone();
        glib::spawn_future_local(async move {
            loop {
                let wait = if this.refresh_weather().await { refresh } else { RETRY_SECONDS };
                glib::timeout_future_seconds(wait).await;
            }
        });
        let this = tile.clone();
        glib::spawn_future_local(async move {
            loop {
                let wait = if this.refresh_radar().await {
                    RADAR_REFRESH_SECONDS
                } else {
                    RETRY_SECONDS
                };
                glib::timeout_future_seconds(wait).await;
            }
        });
        tile
    }

    pub fn refresh(self: &Rc<Self>) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.refresh_weather().await;
            this.refresh_radar().await;
        });
    }

    async fn refresh_weather(&self) -> bool {
        match self.load().await {
            Ok(weather) => {
                self.show(&weather);
                true
            }
            Err(e) => {
                eprintln!("weather: {e}");
                // Whatever was loaded before stays on screen.
                self.status.set_label("Weather update failed, retrying");
                self.status.set_tooltip_text(Some(&e));
                false
            }
        }
    }

    async fn load(&self) -> Result<Weather, String> {
        let known = self.location.borrow().clone();
        let location = match known {
            Some(location) => location,
            None => {
                let found = data::locate(&self.session).await?;
                self.location.replace(Some(found.clone()));
                found
            }
        };
        self.radar.set_center(location.latitude, location.longitude);
        data::fetch(&self.session, &location).await
    }

    async fn refresh_radar(&self) -> bool {
        self.radar.refresh().await.map_err(|e| eprintln!("radar: {e}")).is_ok()
    }

    fn show(&self, w: &Weather) {
        self.temperature
            .set_label(&w.temperature.map_or("–".into(), |t| format!("{t:.0}°F")));
        self.place.set_label(&w.place);
        self.conditions.set_label(&w.conditions);
        self.status.set_tooltip_text(None);
        if let Some(time) = glib::DateTime::now_local().ok().and_then(|t| t.format("%-I:%M %p").ok())
        {
            self.status.set_label(&format!("Updated {time}"));
        }
        self.cards.update(w);

        while let Some(child) = self.forecast.first_child() {
            self.forecast.remove(&child);
        }
        for period in w.forecast.iter().take(7) {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
            column.add_css_class("period");
            let line = |text: &str, class: &str| {
                let l = label(class);
                l.set_label(text);
                l.set_xalign(0.5);
                l.set_justify(gtk::Justification::Center);
                column.append(&l);
                l
            };
            line(&period.name, "name");
            line(&format!("{:.0}°", period.temperature), "degrees");
            let text = line(&period.short_forecast, "text");
            text.set_wrap(true);
            text.set_wrap_mode(pango::WrapMode::WordChar);
            text.set_lines(2);
            text.set_vexpand(true);
            text.set_tooltip_text(Some(&period.short_forecast));
            if let Some(wind) = &period.wind_speed {
                line(wind, "text");
            }
            self.forecast.append(&column);
        }
    }

    fn build(self: &Rc<Self>) {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        head.add_css_class("head");
        let summary = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        summary.append(&self.place);
        summary.append(&self.conditions);
        summary.append(&self.status);
        self.temperature.set_ellipsize(pango::EllipsizeMode::None);
        let reload = gtk::Button::builder()
            .label("↻")
            .tooltip_text("Refresh weather and radar")
            .valign(gtk::Align::Center)
            .build();
        let this = Rc::downgrade(self);
        reload.connect_clicked(move |_| {
            if let Some(tile) = this.upgrade() {
                tile.refresh();
            }
        });
        head.append(&self.temperature);
        head.append(&summary);
        head.append(&reload);

        let grid = gtk::Grid::builder()
            .column_homogeneous(true)
            .row_homogeneous(true)
            .column_spacing(10)
            .row_spacing(10)
            .build();
        for (i, card) in self.cards.iter().enumerate() {
            let i = i as i32;
            card.root.set_hexpand(true);
            grid.attach(&card.root, i % 3, i / 3, 1, 1);
        }

        self.radar.add_css_class("map");
        self.radar.set_vexpand(true);
        self.radar.set_size_request(-1, 260);
        let credit = label("credit");
        credit.set_label("© OpenStreetMap contributors · Radar: RainViewer");
        credit.set_halign(gtk::Align::End);
        credit.set_valign(gtk::Align::End);
        let map = gtk::Overlay::builder().child(&self.radar).build();
        map.add_overlay(&credit);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.add_css_class("body");
        body.append(&grid);
        body.append(&map);
        body.append(&self.radar_controls());
        body.append(&self.forecast);

        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&head);
        page.append(&body);
        self.root.set_child(Some(&page));
    }

    fn radar_controls(&self) -> gtk::Box {
        let play = gtk::Button::builder().label("Pause").width_request(80).build();
        let timeline = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        timeline.set_hexpand(true);
        let time = label("time");
        time.set_width_chars(8);

        let (scale, text) = (timeline.clone(), time.clone());
        self.radar.connect_frame(move |index, count, unix| {
            scale.set_range(0.0, count.saturating_sub(1).max(1) as f64);
            scale.set_value(index as f64);
            let when = glib::DateTime::from_unix_local(unix).and_then(|t| t.format("%-I:%M %p"));
            text.set_label(&when.unwrap_or_default());
        });
        let radar = self.radar.clone();
        play.connect_clicked(move |button| {
            radar.set_playing(!radar.is_playing());
            button.set_label(if radar.is_playing() { "Pause" } else { "Play" });
        });
        // Dragging the timeline pauses the animation.
        let (radar, button) = (self.radar.clone(), play.clone());
        timeline.connect_change_value(move |_, _, value| {
            radar.set_playing(false);
            button.set_label("Play");
            radar.show_frame(value.round().max(0.0) as usize);
            glib::Propagation::Stop
        });

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        controls.add_css_class("controls");
        controls.append(&play);
        controls.append(&timeline);
        controls.append(&time);
        controls
    }
}
