use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub columns: i32,
    pub rows: i32,
    pub screen_off: Option<ScreenOff>,
    #[serde(rename = "tile")]
    pub tiles: Vec<Tile>,
}

/// Hours during which an unused screen is turned off, in minutes after midnight.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenOff {
    #[serde(deserialize_with = "time_of_day")]
    pub from: u32,
    #[serde(deserialize_with = "time_of_day")]
    pub to: u32,
    #[serde(default = "idle_minutes")]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub idle_minutes: u32,
}

impl ScreenOff {
    /// Whether a minute of the day is in this range, which may cross midnight.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn contains(&self, minute: u32) -> bool {
        if self.from <= self.to {
            (self.from..self.to).contains(&minute)
        } else {
            minute >= self.from || minute < self.to
        }
    }
}

fn time_of_day<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let text = String::deserialize(d)?;
    text.split_once(':')
        .and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)))
        .filter(|(h, m)| *h < 24 && *m < 60)
        .map(|(h, m)| h * 60 + m)
        .ok_or_else(|| serde::de::Error::custom(format!("'{text}' is not a time like \"23:00\"")))
}

fn idle_minutes() -> u32 {
    5
}

#[derive(Debug, Deserialize)]
pub struct Tile {
    pub title: String,
    pub column: i32,
    pub row: i32,
    #[serde(default = "one")]
    pub width: i32,
    #[serde(default = "one")]
    pub height: i32,
    /// Movies from VLC open in the lower half of this tile.
    #[serde(default)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub movie: bool,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Web {
        url: String,
        #[serde(default)]
        refresh_minutes: u32,
        #[serde(default)]
        allow_location: bool,
        #[serde(default = "full_zoom")]
        zoom: f64,
    },
    Weather {
        latitude: Option<f64>,
        longitude: Option<f64>,
        place: Option<String>,
        #[serde(default = "weather_refresh")]
        refresh_minutes: u32,
        #[serde(default = "yes")]
        dark: bool,
    },
    Clock {
        #[serde(default = "default_fps")]
        fps: u32,
        #[serde(default = "yes")]
        fun_facts: bool,
    },
}

fn one() -> i32 {
    1
}
fn full_zoom() -> f64 {
    1.0
}
fn weather_refresh() -> u32 {
    15
}
fn yes() -> bool {
    true
}
fn default_fps() -> u32 {
    30
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if config.columns < 1 || config.rows < 1 {
            return Err("columns and rows must be at least 1".into());
        }
        if config.screen_off.as_ref().is_some_and(|s| s.from == s.to) {
            return Err("screen_off: from and to must differ".into());
        }
        if config.tiles.iter().filter(|t| t.movie).count() > 1 {
            return Err("only one tile can have movie = true".into());
        }
        for (i, t) in config.tiles.iter().enumerate() {
            let inside = t.column >= 0
                && t.row >= 0
                && t.width >= 1
                && t.height >= 1
                && t.column.saturating_add(t.width) <= config.columns
                && t.row.saturating_add(t.height) <= config.rows;
            if !inside {
                return Err(format!("tile '{}' does not fit in the grid", t.title));
            }
            if let Kind::Weather { latitude, longitude, .. } = &t.kind {
                let valid = match (latitude, longitude) {
                    (None, None) => true,
                    (Some(lat), Some(lon)) => lat.abs() <= 85.0 && lon.abs() <= 180.0,
                    _ => false,
                };
                if !valid {
                    return Err(format!("tile '{}' needs a valid latitude and longitude, or neither", t.title));
                }
            }
            let overlaps = config.tiles[..i].iter().any(|o| {
                t.column < o.column + o.width
                    && o.column < t.column + t.width
                    && t.row < o.row + o.height
                    && o.row < t.row + t.height
            });
            if overlaps {
                return Err(format!("tile '{}' overlaps another tile", t.title));
            }
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_config_is_valid() {
        let c = Config::parse(include_str!("../dashboard.toml")).unwrap();
        assert_eq!(c.tiles.len(), 2);
    }

    #[test]
    fn screen_off_hours() {
        let parse = |from: &str, to: &str| {
            Config::parse(&format!(
                "columns=1\nrows=1\n[screen_off]\nfrom='{from}'\nto='{to}'\n\
                 [[tile]]\ntype='clock'\ntitle='t'\ncolumn=0\nrow=0\n"
            ))
            .map(|c| c.screen_off.unwrap())
        };
        let night = parse("23:00", "06:00").unwrap();
        assert!(night.contains(23 * 60) && night.contains(0) && night.contains(359));
        assert!(!night.contains(360) && !night.contains(1379));
        let day = parse("09:30", "17:00").unwrap();
        assert!(day.contains(570) && !day.contains(569) && !day.contains(1020));
        assert!(parse("24:00", "06:00").is_err() && parse("6", "7:00").is_err());
        assert!(parse("06:00", "06:00").is_err());
    }

    #[test]
    fn rejects_out_of_grid_and_overlap() {
        let tile = |col| format!("[[tile]]\ntype='clock'\ntitle='t'\ncolumn={col}\nrow=0\n");
        let head = "columns=2\nrows=1\n";
        assert!(Config::parse(&format!("{head}{}", tile(2))).is_err());
        assert!(Config::parse(&format!("{head}{}{}", tile(0), tile(0))).is_err());
        assert!(Config::parse(&format!("{head}{}{}", tile(0), tile(1))).is_ok());
        let movie = |col| format!("{}movie=true\n", tile(col));
        assert!(Config::parse(&format!("{head}{}{}", movie(0), tile(1))).is_ok());
        assert!(Config::parse(&format!("{head}{}{}", movie(0), movie(1))).is_err());
    }
}
