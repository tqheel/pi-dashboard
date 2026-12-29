//! Fun facts for the clock tile, as in ascii_clock/main.py.
use crate::http;
use gtk::glib;

const URL: &str = "https://uselessfacts.jsph.pl/api/v2/facts/random";

const FALLBACK: [&str; 8] = [
    "Honey never spoils. Archaeologists have found 3000-year-old honey in Egyptian tombs that's still edible.",
    "A group of flamingos is called a 'flamboyance'.",
    "Octopuses have three hearts and blue blood.",
    "Bananas are berries, but strawberries aren't.",
    "The shortest war in history lasted 38 minutes.",
    "A day on Venus is longer than a year on Venus.",
    "Wombat poop is cube-shaped.",
    "The inventor of the Pringles can is buried in one.",
];

#[derive(serde::Deserialize)]
struct Fact {
    text: String,
}

fn fallback() -> String {
    FALLBACK[glib::random_int_range(0, FALLBACK.len() as i32) as usize].to_string()
}

/// A new fact, or a built-in one if the request fails.
pub async fn fetch(session: &soup::Session) -> String {
    http::get_json::<Fact>(session, URL).await.map_or_else(|_| fallback(), |f| f.text)
}
