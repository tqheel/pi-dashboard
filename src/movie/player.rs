//! Plays one file with GStreamer into a GTK paintable.
use gst::{ClockTime, prelude::*};
use gtk::{gdk, glib};
use std::cell::Cell;
use std::rc::Rc;

pub enum Event {
    Ended,
    Failed(String),
}

#[derive(Clone, Copy)]
struct Seek {
    to: ClockTime,
    /// Exact seeks land on the requested frame, others on the nearest quick one.
    exact: bool,
}

/// Seeks run one at a time. The newest request made meanwhile waits in `queued`.
#[derive(Default)]
struct State {
    busy: Cell<bool>,
    queued: Cell<Option<Seek>>,
    target: Cell<Option<ClockTime>>,
    playing: Cell<bool>,
}

pub struct Player {
    pub paintable: gdk::Paintable,
    pipeline: gst::Element,
    state: Rc<State>,
    _watch: gst::bus::BusWatchGuard,
}

impl Player {
    /// Starts playing at `start` as soon as the file is ready.
    pub fn new(
        uri: &str,
        start: ClockTime,
        on_event: impl Fn(Event) + 'static,
    ) -> Result<Self, String> {
        gst::init().map_err(|e| e.to_string())?;
        let sink = gst::ElementFactory::make("gtk4paintablesink")
            .build()
            .map_err(|_| "The GStreamer GTK 4 plugin is missing (gstreamer1.0-gtk4)")?;
        let pipeline = gst::ElementFactory::make("playbin3")
            .property("uri", uri)
            .property("video-sink", &sink)
            .build()
            .map_err(|e| e.to_string())?;
        // Loading counts as busy, so the start position waits until the file is ready.
        let state = Rc::new(State {
            busy: Cell::new(true),
            queued: Cell::new(Some(Seek { to: start, exact: true })),
            target: Cell::new(Some(start)),
            playing: Cell::new(true),
        });

        let bus = pipeline.bus().ok_or("The player has no message bus")?;
        let (weak, shared) = (pipeline.downgrade(), state.clone());
        let watch = bus
            .add_watch_local(move |_, message| {
                let Some(pipeline) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                match message.view() {
                    gst::MessageView::AsyncDone(_) => shared.settled(&pipeline),
                    gst::MessageView::Eos(_) => on_event(Event::Ended),
                    gst::MessageView::Error(e) => {
                        on_event(Event::Failed(e.error().message().to_string()));
                    }
                    _ => {}
                }
                glib::ControlFlow::Continue
            })
            .map_err(|e| e.to_string())?;
        let paintable = sink.property("paintable");
        let player = Self { paintable, pipeline, state, _watch: watch };
        player.pipeline.set_state(gst::State::Paused).map_err(|_| "Could not open the movie")?;
        Ok(player)
    }

    pub fn is_playing(&self) -> bool {
        self.state.playing.get()
    }

    pub fn set_playing(&self, playing: bool) {
        self.state.playing.set(playing);
        if !self.state.busy.get() {
            self.state.apply(&self.pipeline);
        }
    }

    /// Where playback is, or is about to be while a seek is under way.
    pub fn position(&self) -> ClockTime {
        self.state
            .target
            .get()
            .or_else(|| self.pipeline.query_position())
            .unwrap_or(ClockTime::ZERO)
    }

    pub fn duration(&self) -> Option<ClockTime> {
        self.pipeline.query_duration()
    }

    pub fn seek(&self, to: ClockTime, exact: bool) {
        // Stay clear of the very end, which would close the movie.
        let last = self.duration().map(|d| d.saturating_sub(ClockTime::from_seconds(2)));
        let seek = Seek { to: last.map_or(to, |last| to.min(last)), exact };
        self.state.target.set(Some(seek.to));
        if self.state.busy.get() {
            self.state.queued.set(Some(seek));
        } else {
            self.state.start(&self.pipeline, seek);
        }
    }

    pub fn skip(&self, seconds: i64) {
        let distance = ClockTime::from_seconds(seconds.unsigned_abs());
        let from = self.position();
        let to = if seconds < 0 { from.saturating_sub(distance) } else { from + distance };
        self.seek(to, true);
    }

    /// `volume` is a slider position from 0 to 1. Cubing it matches how loudness is heard.
    pub fn set_volume(&self, volume: f64, muted: bool) {
        self.pipeline.set_property("volume", volume.clamp(0.0, 1.0).powi(3));
        self.pipeline.set_property("mute", muted);
    }
}

impl State {
    fn start(&self, pipeline: &gst::Element, seek: Seek) {
        let how = if seek.exact { gst::SeekFlags::ACCURATE } else { gst::SeekFlags::KEY_UNIT };
        self.busy.set(true);
        if let Err(e) = pipeline.seek_simple(gst::SeekFlags::FLUSH | how, seek.to) {
            // For example a live stream, which cannot seek.
            eprintln!("movie: {e}");
            self.idle(pipeline);
        }
    }

    /// The file finished loading, or a seek finished.
    fn settled(&self, pipeline: &gst::Element) {
        match self.queued.take() {
            Some(seek) => self.start(pipeline, seek),
            None => self.idle(pipeline),
        }
    }

    fn idle(&self, pipeline: &gst::Element) {
        self.busy.set(false);
        self.target.set(None);
        self.apply(pipeline);
    }

    fn apply(&self, pipeline: &gst::Element) {
        let state = if self.playing.get() { gst::State::Playing } else { gst::State::Paused };
        if let Err(e) = pipeline.set_state(state) {
            eprintln!("movie: {e}");
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
