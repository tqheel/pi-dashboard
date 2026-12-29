//! Weather.gov client (US locations only) and the unit conversions around it.
use crate::http;
use gtk::glib;
use serde::Deserialize;

const HOUR: i64 = 3600;

#[derive(Clone, Debug)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub name: Option<String>,
}

/// Approximate location from this network's public IP address.
pub async fn locate(session: &soup::Session) -> Result<Location, String> {
    #[derive(Deserialize)]
    struct Reply {
        latitude: f64,
        longitude: f64,
        city: Option<String>,
        region: Option<String>,
    }
    let r: Reply = http::get_json(session, "https://ipapi.co/json/").await?;
    let name = r.city.zip(r.region).map(|(city, region)| format!("{city}, {region}"));
    Ok(Location { latitude: r.latitude, longitude: r.longitude, name })
}

#[derive(Default, Deserialize)]
struct Quantity {
    value: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Observation {
    timestamp: String,
    text_description: Option<String>,
    temperature: Quantity,
    dewpoint: Quantity,
    wind_direction: Quantity,
    wind_speed: Quantity,
    wind_gust: Quantity,
    barometric_pressure: Quantity,
    visibility: Quantity,
    relative_humidity: Quantity,
    wind_chill: Quantity,
    heat_index: Quantity,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Period {
    pub name: String,
    pub temperature: f64,
    pub short_forecast: String,
    pub wind_speed: Option<String>,
    #[serde(default)]
    probability_of_precipitation: Option<QuantityValue>,
}

#[derive(Clone, Debug, Deserialize)]
struct QuantityValue {
    value: Option<f64>,
}

impl Period {
    pub fn rain_chance(&self) -> Option<f64> {
        self.probability_of_precipitation.as_ref().and_then(|p| p.value)
    }
}

/// Imperial units throughout. `None` means the station did not report it.
#[derive(Debug, Default)]
pub struct Weather {
    pub place: String,
    pub conditions: String,
    pub temperature: Option<f64>,
    pub feels_like: Option<f64>,
    pub wind: Option<f64>,
    pub wind_from: Option<f64>,
    pub gust: Option<f64>,
    pub humidity: Option<f64>,
    pub dewpoint: Option<f64>,
    pub visibility: Option<f64>,
    /// (unix time, inHg), oldest first, covering the last few hours.
    pub pressure: Vec<(i64, f64)>,
    pub forecast: Vec<Period>,
}

pub async fn fetch(session: &soup::Session, location: &Location) -> Result<Weather, String> {
    #[derive(Deserialize)]
    struct Feature<T> {
        properties: T,
    }
    #[derive(Deserialize)]
    struct Collection<T> {
        features: Vec<T>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Point {
        forecast: String,
        observation_stations: String,
        relative_location: Feature<Place>,
    }
    #[derive(Deserialize)]
    struct Place {
        city: String,
        state: String,
    }
    #[derive(Deserialize)]
    struct Station {
        id: String,
    }
    #[derive(Deserialize)]
    struct Forecast {
        periods: Vec<Period>,
    }

    let url = format!(
        "https://api.weather.gov/points/{:.4},{:.4}",
        location.latitude, location.longitude
    );
    let point = http::get_json::<Feature<Point>>(session, &url).await?.properties;
    let forecast = http::get_json::<Feature<Forecast>>(session, &point.forecast)
        .await?
        .properties
        .periods;
    let stations: Collection<Station> =
        http::get_json(session, &point.observation_stations).await?;
    let station = stations.features.first().ok_or("no weather station nearby")?;
    let url = format!("{}/observations?limit=40", station.id);
    let observations: Collection<Feature<Observation>> = http::get_json(session, &url).await?;

    let now = glib::real_time() / 1_000_000;
    let mut recent: Vec<(i64, Observation)> = observations
        .features
        .into_iter()
        .filter_map(|f| {
            let time = glib::DateTime::from_iso8601(&f.properties.timestamp, None).ok()?;
            Some((time.to_unix(), f.properties))
        })
        .filter(|(time, _)| now - time <= 7 * HOUR)
        .collect();
    recent.sort_by_key(|(time, _)| -time);

    let place = &point.relative_location.properties;
    let mut weather = summarize(&recent, now);
    weather.place = location
        .name
        .clone()
        .unwrap_or_else(|| format!("{}, {}", place.city, place.state));
    if weather.conditions.is_empty() {
        // Stations often leave the description blank; the forecast always has one.
        weather.conditions =
            forecast.first().map(|p| p.short_forecast.clone()).unwrap_or_default();
    }
    weather.forecast = forecast;
    Ok(weather)
}

/// `recent` is newest first.
fn summarize(recent: &[(i64, Observation)], now: i64) -> Weather {
    let mut weather = Weather {
        pressure: recent
            .iter()
            .rev()
            .filter_map(|(t, o)| Some((*t, o.barometric_pressure.value? / 3386.39)))
            .collect(),
        ..Default::default()
    };
    // Current values come from one report, so that they belong together.
    let Some((_, o)) = recent
        .iter()
        .find(|(t, o)| now - t <= 3 * HOUR && o.temperature.value.is_some())
    else {
        return weather;
    };
    let mph = |q: &Quantity| q.value.map(|kmh| kmh * 0.621371);
    weather.conditions = o.text_description.clone().unwrap_or_default();
    weather.temperature = o.temperature.value.map(fahrenheit);
    weather.wind = mph(&o.wind_speed);
    weather.wind_from = o.wind_direction.value;
    weather.gust = mph(&o.wind_gust);
    weather.humidity = o.relative_humidity.value;
    weather.dewpoint = o.dewpoint.value.map(fahrenheit);
    weather.visibility = o.visibility.value.map(|m| m / 1609.34);
    weather.feels_like = o
        .wind_chill
        .value
        .or(o.heat_index.value)
        .map(fahrenheit)
        .or_else(|| {
            Some(feels_like(weather.temperature?, weather.wind.unwrap_or(0.0), weather.humidity))
        });
    weather
}

fn fahrenheit(celsius: f64) -> f64 {
    celsius * 9.0 / 5.0 + 32.0
}

/// NWS wind chill and heat index formulas, each only in the range it is defined for.
fn feels_like(t: f64, wind: f64, humidity: Option<f64>) -> f64 {
    if t <= 50.0 && wind > 3.0 {
        let v = wind.powf(0.16);
        return 35.74 + 0.6215 * t - 35.75 * v + 0.4275 * t * v;
    }
    match humidity {
        Some(rh) if t >= 80.0 && rh >= 40.0 => {
            -42.379 + 2.04901523 * t + 10.14333127 * rh
                - 0.22475541 * t * rh
                - 0.00683783 * t * t
                - 0.05481717 * rh * rh
                + 0.00122874 * t * t * rh
                + 0.00085282 * t * rh * rh
                - 0.00000199 * t * t * rh * rh
        }
        _ => t,
    }
}

pub fn compass(degrees: f64) -> &'static str {
    const NAMES: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    NAMES[(degrees / 22.5).round() as usize % 16]
}

/// Change over the last three hours or so, or `None` without enough history.
pub fn pressure_change(history: &[(i64, f64)]) -> Option<f64> {
    let (latest, value) = *history.last()?;
    let (_, earlier) = history
        .iter()
        .rev()
        .find(|(time, _)| latest - time >= 5 * HOUR / 2)?;
    Some(value - earlier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feels_like_matches_nws_tables() {
        assert_eq!(feels_like(30.0, 10.0, None).round(), 21.0);
        assert_eq!(feels_like(90.0, 5.0, Some(70.0)).round(), 106.0);
        assert_eq!(feels_like(65.0, 15.0, Some(50.0)), 65.0);
        assert_eq!(feels_like(40.0, 2.0, None), 40.0);
    }

    #[test]
    fn compass_wraps_around() {
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(225.0), "SW");
        assert_eq!(compass(355.0), "N");
    }

    #[test]
    fn pressure_needs_history() {
        assert_eq!(pressure_change(&[(0, 30.0), (HOUR, 29.0)]), None);
        assert_eq!(pressure_change(&[(0, 30.0), (3 * HOUR, 29.5)]), Some(-0.5));
    }

    #[test]
    fn skips_stale_and_empty_reports() {
        let report = |json: &str| serde_json::from_str::<Observation>(json).unwrap();
        let recent = vec![
            (10 * HOUR, report(r#"{"temperature":{"value":null}}"#)),
            (9 * HOUR, report(r#"{"temperature":{"value":10},"windSpeed":{"value":0}}"#)),
        ];
        assert_eq!(summarize(&recent, 10 * HOUR).temperature, Some(50.0));
        assert_eq!(summarize(&recent, 20 * HOUR).temperature, None);
    }
}
