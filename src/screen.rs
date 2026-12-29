//! Turns the screen off at night when nobody is using the computer.
//!
//! During the configured hours this runs `swayidle`, which turns the outputs off through
//! `wlopm` after some minutes without input and back on at the next key or mouse movement.
use crate::config::ScreenOff;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::rc::Rc;

const SIGTERM: i32 = 15;
const CHECK_SECONDS: u32 = 10;

#[derive(Clone, Default)]
pub struct Schedule {
    process: Rc<RefCell<Option<gio::Subprocess>>>,
    held: Rc<Cell<bool>>,
}

impl Schedule {
    /// Keeps the screen on, whatever the hour. Takes effect at the next check.
    pub fn hold(&self, on: bool) {
        self.held.set(on);
    }

    pub fn start(&self, hours: ScreenOff) {
        let schedule = self.clone();
        let mut was_active = false;
        let mut check = move || {
            if let Ok(now) = glib::DateTime::now_local() {
                let active = !schedule.held.get()
                    && hours.contains((now.hour() * 60 + now.minute()) as u32);
                if active && !was_active {
                    schedule.watch(hours.idle_minutes);
                } else if !active && was_active {
                    schedule.stop();
                }
                was_active = active;
            }
            glib::ControlFlow::Continue
        };
        check();
        glib::timeout_add_seconds_local(CHECK_SECONDS, check);
    }

    fn watch(&self, idle_minutes: u32) {
        let seconds = idle_minutes.max(1).saturating_mul(60).to_string();
        // setpriv stops swayidle even if the dashboard crashes, so the screen is never
        // left under its control. When stopped, swayidle turns the screen back on.
        let command = [
            "setpriv", "--pdeathsig", "TERM", "swayidle", "-w", "timeout", &seconds,
            "wlopm --off '*'", "resume", "wlopm --on '*'",
        ];
        let argv: Vec<&OsStr> = command.iter().map(OsStr::new).collect();
        match gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDOUT_SILENCE) {
            Ok(process) => {
                self.process.replace(Some(process));
            }
            Err(e) => eprintln!("screen_off: {e}"),
        }
    }

    pub fn stop(&self) {
        if let Some(process) = self.process.take() {
            process.send_signal(SIGTERM);
            if let Err(e) = process.wait(gio::Cancellable::NONE) {
                eprintln!("screen_off: {e}");
            }
        }
    }
}
