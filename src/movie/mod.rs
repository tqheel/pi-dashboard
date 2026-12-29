//! Takes over the movie that is open in VLC and shows it in the lower half of a tile.
mod player;
mod vlc;

use crate::screen::Schedule;
use gst::ClockTime;
use gtk::{gio, glib, prelude::*};
use player::{Event, Player};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use vlc::Vlc;

pub const CSS: &str = include_str!("style.css");
const SKIP_SECONDS: i64 = 10;
const VOLUME_STEP: f64 = 0.05;

/// Shows a widget for a few seconds at a time. This also keeps controls from being
/// on screen permanently, where they could leave a mark.
#[derive(Clone)]
struct AutoHide {
    widget: gtk::Widget,
    timer: Rc<RefCell<Option<glib::SourceId>>>,
    seconds: u32,
}

impl AutoHide {
    fn new(widget: &impl IsA<gtk::Widget>, seconds: u32) -> Self {
        widget.set_visible(false);
        Self { widget: widget.clone().upcast(), timer: Rc::default(), seconds }
    }

    fn show(&self) {
        self.widget.set_visible(true);
        let this = self.clone();
        let timer = glib::timeout_add_seconds_local_once(self.seconds, move || {
            this.timer.take();
            this.widget.set_visible(false);
        });
        if let Some(previous) = self.timer.replace(Some(timer)) {
            previous.remove();
        }
    }

    /// Shows the widget whenever the mouse moves over `area`.
    fn follow_mouse(&self, area: &impl IsA<gtk::Widget>) {
        let motion = gtk::EventControllerMotion::new();
        let (this, last) = (self.clone(), Cell::new(None));
        motion.connect_motion(move |_, x, y| {
            // GTK also reports motion when only the layout under the mouse changed.
            if last.replace(Some((x, y))).is_some_and(|previous| previous != (x, y)) {
                this.show();
            }
        });
        area.add_controller(motion);
    }
}

pub struct Movie {
    /// The movie half, hidden unless a movie is open.
    pub frame: gtk::Frame,
    picture: gtk::Picture,
    play: gtk::Button,
    mute: gtk::Button,
    timeline: gtk::Scale,
    time: gtk::Label,
    volume: gtk::Scale,
    controls: AutoHide,
    note: gtk::Label,
    note_timer: AutoHide,
    player: RefCell<Option<Player>>,
    vlc: RefCell<Option<Vlc>>,
    /// Movie and position to continue with if VLC has been closed meanwhile.
    last: RefCell<Option<(String, ClockTime)>>,
    muted: Cell<bool>,
    screen: Schedule,
}

fn button(icon: &str, action: &str, tip: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).action_name(action).tooltip_text(tip).build()
}

fn clock_time(time: ClockTime) -> String {
    let s = time.seconds();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Movie {
    /// Adds the movie to `tile`. Returns it with the widget to show instead of `tile`.
    pub fn attach(tile: &gtk::Frame, app: &gtk::Application, screen: Schedule) -> (Rc<Self>, gtk::Box) {
        let play = button("media-playback-pause-symbolic", "app.play-pause", "Pause or play (Space)");
        let mute = button("audio-volume-high-symbolic", "app.mute", "Mute (M)");
        let timeline = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        timeline.set_hexpand(true);
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, VOLUME_STEP);
        volume.set_value(1.0);
        volume.set_width_request(90);
        volume.set_tooltip_text(Some("Volume (Up and Down)"));
        let time = gtk::Label::new(None);

        let bar = gtk::Box::builder().spacing(4).valign(gtk::Align::End).css_classes(["bar"]).build();
        bar.append(&play);
        bar.append(&button("media-seek-backward-symbolic", "app.back", "Back 10 seconds (Left)"));
        bar.append(&button("media-seek-forward-symbolic", "app.forward", "Forward 10 seconds (Right)"));
        bar.append(&timeline);
        bar.append(&time);
        bar.append(&mute);
        bar.append(&volume);
        bar.append(&button("window-close-symbolic", "app.movie", "Back to VLC (V)"));

        let picture = gtk::Picture::builder().vexpand(true).hexpand(true).build();
        let view = gtk::Overlay::builder().child(&picture).css_classes(["movie"]).build();
        view.add_overlay(&bar);
        let frame = gtk::Frame::builder().label("Movie").child(&view).visible(false).build();

        // The tile itself gets a start button and a place for messages.
        let start = gtk::Button::builder()
            .label("▶ Movie from VLC")
            .action_name("app.movie")
            .tooltip_text("Continue the movie that is open in VLC here (V)")
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .css_classes(["movie-start"])
            .build();
        let note = gtk::Label::builder()
            .wrap(true)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .css_classes(["movie-note"])
            .build();
        let content = tile.child();
        tile.set_child(gtk::Widget::NONE);
        let over = gtk::Overlay::new();
        over.set_child(content.as_ref());
        over.add_overlay(&start);
        over.add_overlay(&note);
        tile.set_child(Some(&over));

        let start_timer = AutoHide::new(&start, 3);
        start_timer.follow_mouse(&over);
        let controls = AutoHide::new(&bar, 3);
        controls.follow_mouse(&view);

        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .homogeneous(true)
            .build();
        column.append(tile);
        column.append(&frame);

        let movie = Rc::new(Self {
            frame,
            picture,
            play,
            mute,
            timeline,
            time,
            volume,
            controls,
            note_timer: AutoHide::new(&note, 6),
            note,
            player: RefCell::default(),
            vlc: RefCell::default(),
            last: RefCell::default(),
            muted: Cell::new(false),
            screen,
        });
        movie.connect(app);
        (movie, column)
    }

    fn connect(self: &Rc<Self>, app: &gtk::Application) {
        type Command = fn(&Rc<Movie>);
        let commands: [(&str, Command); 7] = [
            ("movie", |m| m.toggle()),
            ("play-pause", |m| m.control(|p| p.set_playing(!p.is_playing()))),
            ("back", |m| m.control(|p| p.skip(-SKIP_SECONDS))),
            ("forward", |m| m.control(|p| p.skip(SKIP_SECONDS))),
            ("mute", |m| m.set_muted(!m.muted.get())),
            ("volume-up", |m| m.volume.set_value(m.volume.value() + VOLUME_STEP)),
            ("volume-down", |m| m.volume.set_value(m.volume.value() - VOLUME_STEP)),
        ];
        for (name, command) in commands {
            let action = gio::SimpleAction::new(name, None);
            let movie = self.clone();
            action.connect_activate(move |_, _| command(&movie));
            app.add_action(&action);
        }

        let movie = Rc::downgrade(self);
        self.timeline.connect_change_value(move |_, _, seconds| {
            if let Some(movie) = movie.upgrade() {
                let to = ClockTime::from_mseconds((seconds.max(0.0) * 1000.0) as u64);
                movie.control(|p| p.seek(to, false));
            }
            glib::Propagation::Stop
        });
        let movie = Rc::downgrade(self);
        self.volume.connect_value_changed(move |_| {
            if let Some(movie) = movie.upgrade() {
                movie.set_muted(false);
            }
        });
        let movie = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(movie) = movie.upgrade() else {
                return glib::ControlFlow::Break;
            };
            movie.update();
            glib::ControlFlow::Continue
        });
    }

    pub fn is_open(&self) -> bool {
        self.player.borrow().is_some()
    }

    fn toggle(self: &Rc<Self>) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    fn open(self: &Rc<Self>) {
        let vlc = Vlc::find();
        let from_vlc = vlc
            .as_ref()
            .map(|v| (v.uri.clone(), ClockTime::from_useconds(v.position.max(0) as u64)));
        let Some((uri, start)) = from_vlc.or_else(|| self.last.borrow().clone()) else {
            return self.tell("Open a movie in VLC first, then press V");
        };
        if let Some(vlc) = &vlc {
            vlc.pause();
        }
        self.vlc.replace(vlc);
        self.last.replace(Some((uri.clone(), start)));

        let movie = Rc::downgrade(self);
        let on_event = move |event| {
            // Closing drops the player, which must not happen inside its own callback.
            let movie = movie.clone();
            glib::idle_add_local_once(move || {
                let Some(movie) = movie.upgrade() else { return };
                match event {
                    Event::Ended => {
                        movie.shut();
                        movie.last.take();
                    }
                    Event::Failed(e) => {
                        movie.shut();
                        movie.tell(&format!("Could not play this movie: {e}"));
                    }
                }
            });
        };
        match Player::new(&uri, start, on_event) {
            Ok(player) => {
                player.set_volume(self.volume.value(), self.muted.get());
                self.picture.set_paintable(Some(&player.paintable));
                self.player.replace(Some(player));
                self.frame.set_visible(true);
                self.controls.show();
                self.update();
            }
            Err(e) => self.tell(&e),
        }
    }

    /// Closes the movie and leaves VLC paused at the same place.
    pub fn close(&self) {
        let Some(position) = self.player.borrow().as_ref().map(Player::position) else {
            return;
        };
        if let Some(vlc) = &*self.vlc.borrow() {
            vlc.set_position(position.useconds() as i64);
        }
        if let Some((_, last)) = &mut *self.last.borrow_mut() {
            *last = position;
        }
        self.shut();
    }

    fn shut(&self) {
        self.player.take();
        self.vlc.take();
        self.frame.set_visible(false);
        self.picture.set_paintable(gtk::gdk::Paintable::NONE);
        self.screen.hold(false);
    }

    fn tell(&self, text: &str) {
        eprintln!("movie: {text}");
        self.note.set_label(text);
        self.note_timer.show();
    }

    fn control(&self, command: impl FnOnce(&Player)) {
        if let Some(player) = &*self.player.borrow() {
            command(player);
            self.controls.show();
        }
        self.update();
    }

    fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.mute.set_icon_name(if muted {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
        });
        self.control(|p| p.set_volume(self.volume.value(), muted));
    }

    fn update(&self) {
        let player = self.player.borrow();
        let Some(player) = &*player else { return };
        self.screen.hold(player.is_playing());
        self.play.set_icon_name(if player.is_playing() {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        let position = player.position();
        let duration = player.duration().unwrap_or(position);
        self.timeline.set_range(0.0, duration.seconds().max(1) as f64);
        self.timeline.set_value(position.mseconds() as f64 / 1000.0);
        self.time.set_label(&format!("{} / {}", clock_time(position), clock_time(duration)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times() {
        assert_eq!(clock_time(ClockTime::from_seconds(65)), "1:05");
        assert_eq!(clock_time(ClockTime::from_seconds(3 * 3600 + 7 * 60 + 9)), "3:07:09");
    }
}
