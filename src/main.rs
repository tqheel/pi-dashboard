mod clock;
mod config;
mod facts;
mod font;
mod http;
#[cfg(target_os = "linux")]
mod movie;
#[cfg(target_os = "linux")]
mod screen;
mod weather;
#[cfg(target_os = "linux")]
mod web;

use config::{Config, Kind};
use gtk::{gdk, glib, prelude::*};
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use webkit::prelude::*;

/// Full screen drops the gaps, borders and tile titles so panes reach the edges.
fn set_flush(grid: &gtk::Grid, frames: &[(gtk::Frame, String)], flush: bool) {
    let gap = if flush { 0 } else { GAP as u32 };
    grid.set_row_spacing(gap);
    grid.set_column_spacing(gap);
    for (frame, title) in frames {
        frame.set_label((!flush).then_some(title.as_str()));
        if flush {
            frame.add_css_class("flush");
        } else {
            frame.remove_css_class("flush");
        }
    }
}

const GAP: i32 = 4;

/// First non-option argument, else ~/.config/pi-dashboard/dashboard.toml, else ./dashboard.toml.
fn config_path() -> PathBuf {
    if let Some(arg) = std::env::args_os().skip(1).find(|a| a != "--fullscreen") {
        return arg.into();
    }
    let user = glib::user_config_dir().join("pi-dashboard/dashboard.toml");
    if user.exists() { user } else { "dashboard.toml".into() }
}

fn main() -> glib::ExitCode {
    let path = config_path();
    let loaded = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| Config::parse(&text));
    let config = match loaded {
        Ok(config) => Rc::new(config),
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return glib::ExitCode::FAILURE;
        }
    };
    let app = gtk::Application::builder()
        .application_id("io.github.tqheel.PiDashboard")
        .build();
    #[cfg(target_os = "linux")]
    let schedule = screen::Schedule::default();
    #[cfg(target_os = "linux")]
    if let Some(hours) = config.screen_off.clone() {
        let (starting, stopping) = (schedule.clone(), schedule.clone());
        app.connect_startup(move |_| starting.start(hours.clone()));
        app.connect_shutdown(move |_| stopping.stop());
    }
    #[cfg(unix)]
    for signal in [2, 15] {
        // Leave normally on Ctrl+C and `kill`, so that the screen is turned back on.
        let app = app.clone();
        glib::unix_signal_add_local(signal, move || {
            app.quit();
            glib::ControlFlow::Continue
        });
    }
    app.connect_activate(move |app| {
        // Starting it again while it runs brings the open window forward.
        if let Some(window) = app.windows().first() {
            return window.present();
        }
        build(
            app,
            &config,
            #[cfg(target_os = "linux")]
            &schedule,
        )
    });
    app.run_with_args::<&str>(&[])
}

fn build(
    app: &gtk::Application,
    config: &Config,
    #[cfg(target_os = "linux")] schedule: &screen::Schedule,
) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let grid = gtk::Grid::builder()
        .row_homogeneous(true)
        .column_homogeneous(true)
        .row_spacing(GAP)
        .column_spacing(GAP)
        .build();
    #[cfg(target_os = "linux")]
    let mut web_views = Vec::new();
    let mut weather_tiles = Vec::new();
    let mut frames = Vec::new();
    #[cfg(target_os = "linux")]
    let mut movie = None;

    let css = gtk::CssProvider::new();
    #[cfg(target_os = "linux")]
    let movie_css = movie::CSS;
    #[cfg(not(target_os = "linux"))]
    let movie_css = "";
    css.load_from_string(&format!(
        "frame.flush {{ border: none; border-radius: 0; margin: 0; padding: 0; }}\n{}\n{movie_css}",
        weather::CSS
    ));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    for tile in &config.tiles {
        let content: gtk::Widget = match &tile.kind {
            Kind::Clock { fps, fun_facts } => clock::Clock::new(*fps, *fun_facts).upcast(),
            Kind::Weather { latitude, longitude, place, refresh_minutes, dark } => {
                let location = latitude.zip(*longitude).map(|(latitude, longitude)| {
                    weather::Location { latitude, longitude, name: place.clone() }
                });
                let tile = weather::WeatherTile::new(location, *refresh_minutes, *dark);
                weather_tiles.push(tile.clone());
                tile.root.clone().upcast()
            }
            #[cfg(target_os = "linux")]
            Kind::Web { url, refresh_minutes, allow_location, zoom } => {
                let view = web::new(url, *refresh_minutes, *allow_location, *zoom);
                web_views.push(view.clone());
                view.upcast()
            }
            #[cfg(not(target_os = "linux"))]
            Kind::Web { url, .. } => gtk::Label::builder()
                .label(format!("Web tiles are only available on Linux\n{url}"))
                .justify(gtk::Justification::Center)
                .wrap(true)
                .build()
                .upcast(),
        };
        content.set_hexpand(true);
        content.set_vexpand(true);
        let frame = gtk::Frame::new(Some(&tile.title));
        frame.set_child(Some(&content));
        #[allow(unused_mut)]
        let mut cell: gtk::Widget = frame.clone().upcast();
        #[cfg(target_os = "linux")]
        if tile.movie {
            let (player, column) = movie::Movie::attach(&frame, app, schedule.clone());
            frames.push((player.frame.clone(), "Movie".to_string()));
            movie = Some(player);
            cell = column.upcast();
        }
        grid.attach(&cell, tile.column, tile.row, tile.width, tile.height);
        frames.push((frame, tile.title.clone()));
    }

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Pi Dashboard")
        .default_width(1280)
        .default_height(720)
        .child(&grid)
        .build();

    #[cfg(target_os = "linux")]
    if let Some(movie) = movie.clone() {
        // Quitting hands the movie back to VLC too.
        app.connect_shutdown(move |_| movie.close());
    }

    // F11 toggles full screen, Esc leaves it, F5 refreshes tiles, Ctrl+Q quits.
    // Movie keys are in `movie_action`.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = window.downgrade();
    #[cfg(target_os = "linux")]
    let app = app.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(window) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        #[cfg(target_os = "linux")]
        if let Some(movie) = &movie {
            // Leave typing in a web page alone.
            let typing = gtk::prelude::GtkWindowExt::focus(&window)
                .is_some_and(|w| w.is::<webkit::WebView>());
            let plain = !modifiers.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            );
            if let Some(action) = movie_action(key, movie.is_open()).filter(|_| plain && !typing) {
                app.activate_action(action, None);
                return glib::Propagation::Stop;
            }
        }
        match key {
            gdk::Key::F11 => window.set_fullscreened(!window.is_fullscreen()),
            gdk::Key::Escape if window.is_fullscreen() => window.unfullscreen(),
            gdk::Key::F5 => {
                #[cfg(target_os = "linux")]
                web_views.iter().for_each(|v| v.reload());
                weather_tiles.iter().for_each(|t| t.refresh());
            }
            gdk::Key::q if modifiers.contains(gdk::ModifierType::CONTROL_MASK) => window.close(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    window.connect_fullscreened_notify(move |w| set_flush(&grid, &frames, w.is_fullscreen()));
    if std::env::args_os().any(|a| a == "--fullscreen") {
        window.fullscreen();
    }
    window.present();
}

#[cfg(target_os = "linux")]
fn movie_action(key: gdk::Key, open: bool) -> Option<&'static str> {
    Some(match key {
        gdk::Key::v | gdk::Key::V => "movie",
        _ if !open => return None,
        gdk::Key::space => "play-pause",
        gdk::Key::Left => "back",
        gdk::Key::Right => "forward",
        gdk::Key::Up => "volume-up",
        gdk::Key::Down => "volume-down",
        gdk::Key::m | gdk::Key::M => "mute",
        _ => return None,
    })
}
