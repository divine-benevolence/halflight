//! How bright a screen should be, given where the sun is and what the sky
//! looks like.

use crate::weather::Forecast;
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSettings {
    pub on: bool,
    pub use_weather: bool,
    /// Brightness in full daylight, percent.
    pub day: u8,
    /// Brightness after dark, percent.
    pub night: u8,
}

impl Default for AutoSettings {
    fn default() -> Self {
        Self { on: false, use_weather: true, day: 85, night: 25 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Height of the sun above the horizon in degrees, from the low-precision
/// almanac formula (good to about 0.01 degrees, far more than needed).
pub fn sun_elevation(lat: f64, lon: f64, unix: i64) -> f64 {
    let days = unix as f64 / 86400.0 - 10957.5; // since J2000.0
    let mean_lon = (280.460 + 0.985_647_4 * days).to_radians();
    let anomaly = (357.528 + 0.985_600_3 * days).to_radians();
    let ecl_lon = mean_lon + (1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.000_000_4 * days).to_radians();
    let right_asc = (tilt.cos() * ecl_lon.sin()).atan2(ecl_lon.cos());
    let decl = (tilt.sin() * ecl_lon.sin()).asin();
    let sidereal = (280.460_618_37 + 360.985_647_366_29 * days + lon).to_radians();
    let hour_angle = sidereal - right_asc;
    let lat = lat.to_radians();
    (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos()).asin().to_degrees()
}

/// 0 at the end of civil twilight, 1 once the sun is well up.
fn daylight(elevation: f64) -> f64 {
    let t = ((elevation + 6.0) / 30.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn level_at(s: &AutoSettings, place: &Place, sky: Option<&Forecast>, unix: i64) -> u8 {
    let mut light = daylight(sun_elevation(place.lat, place.lon, unix));
    if s.use_weather {
        if let Some(now) = sky.and_then(|f| f.at(unix)) {
            light *= now.dimming();
        }
    }
    let (day, night) = (s.day as f64, s.night as f64);
    (night + (day - night) * light).round().clamp(0.0, 100.0) as u8
}

/// How one display departs from the shared automatic level, learned from the
/// user moving its slider. Negative scales towards 0, positive towards 100, so
/// the result stays in range and keeps its shape through the day.
pub fn trim_for(auto: u8, wanted: u8) -> f64 {
    let (a, w) = (auto as f64, wanted as f64);
    if w < a {
        w / a - 1.0
    } else if a < 100.0 {
        (w - a) / (100.0 - a)
    } else {
        0.0
    }
}

pub fn apply_trim(auto: u8, trim: f64) -> u8 {
    let a = auto as f64;
    let trim = trim.clamp(-1.0, 1.0);
    let v = if trim < 0.0 { a * (1.0 + trim) } else { a + (100.0 - a) * trim };
    v.round() as u8
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moment {
    pub cloud: u8,
    pub code: u16,
    pub label: &'static str,
}

/// Today from midnight to midnight, for the sky in the panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Day {
    /// One level per quarter hour, 97 points including both midnights.
    pub levels: Vec<u8>,
    /// Height of the sun in degrees, same points.
    pub sun: Vec<f64>,
    /// Cloud cover and weather, same points; `None` where unknown.
    pub sky: Vec<Option<Moment>>,
    /// Position of the present moment, 0..1.
    pub now: f64,
    pub sunrise: Option<String>,
    pub sunset: Option<String>,
}

pub fn day(s: &AutoSettings, place: &Place, sky: Option<&Forecast>, unix: i64) -> Day {
    let local = Local.timestamp_opt(unix, 0).single().unwrap_or_default();
    let since_midnight = {
        use chrono::Timelike;
        local.num_seconds_from_midnight() as i64
    };
    let start = unix - since_midnight;
    let quarters = || (0..=96).map(|q| start + q * 900);
    let levels = quarters().map(|t| level_at(s, place, sky, t)).collect();
    let sun = quarters().map(|t| (sun_elevation(place.lat, place.lon, t) * 10.0).round() / 10.0).collect();
    let sky = quarters()
        .map(|t| {
            let h = sky.filter(|_| s.use_weather)?.at(t)?;
            Some(Moment { cloud: h.cloud.clamp(0.0, 100.0) as u8, code: h.code, label: h.label() })
        })
        .collect();

    let clock = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%H:%M").to_string());
    let up = |minute: i64| sun_elevation(place.lat, place.lon, start + minute * 60) > -0.833;
    let crossing = |rising: bool| {
        (1..=1440).find(|m| up(*m) == rising && up(*m - 1) != rising).and_then(|m| clock(start + m * 60))
    };
    Day { levels, sun, sky, now: since_midnight as f64 / 86400.0, sunrise: crossing(true), sunset: crossing(false) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::Hour;

    const SINGAPORE: (f64, f64) = (1.29, 103.85);

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        chrono::Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    fn place(lat: f64, lon: f64) -> Place {
        Place { name: String::new(), lat, lon }
    }

    #[test]
    fn sun_is_where_the_almanac_says() {
        // Equinox noon on the equator: overhead, less the equation of time.
        assert!(sun_elevation(0.0, 0.0, utc(2026, 3, 20, 12, 7)) > 89.0);
        // Midsummer solar noon at Greenwich: 90 - 51.48 + 23.44.
        let e = sun_elevation(51.48, 0.0, utc(2026, 6, 21, 12, 2));
        assert!((e - 61.96).abs() < 0.1, "{e}");
        // Midnight sun, and polar night.
        assert!(sun_elevation(70.0, 25.0, utc(2026, 6, 21, 22, 20)) > 0.0);
        assert!(sun_elevation(75.0, 25.0, utc(2026, 12, 21, 10, 20)) < 0.0);
        // Singapore, 28 Dec: sun rises about 07:03 local (UTC+8).
        let (lat, lon) = SINGAPORE;
        assert!(sun_elevation(lat, lon, utc(2026, 12, 27, 22, 55)) < -0.833);
        assert!(sun_elevation(lat, lon, utc(2026, 12, 27, 23, 12)) > -0.833);
    }

    #[test]
    fn follows_day_night_and_clouds() {
        let s = AutoSettings { on: true, ..Default::default() };
        let p = place(SINGAPORE.0, SINGAPORE.1);
        let noon = utc(2026, 12, 28, 5, 0);
        let midnight = utc(2026, 12, 28, 16, 0);
        assert_eq!(level_at(&s, &p, None, noon), 85);
        assert_eq!(level_at(&s, &p, None, midnight), 25);

        let storm = Forecast { hours: vec![Hour { unix: noon, cloud: 100.0, code: 95 }] };
        let dim = level_at(&s, &p, Some(&storm), noon);
        assert!((40..70).contains(&dim), "{dim}");
        let ignore = AutoSettings { use_weather: false, ..s };
        assert_eq!(level_at(&ignore, &p, Some(&storm), noon), 85);
    }

    #[test]
    fn trim_reproduces_the_choice_and_stays_in_range() {
        for auto in 1..=100u8 {
            for wanted in 0..=100u8 {
                let t = trim_for(auto, wanted);
                if auto < 100 || wanted <= auto {
                    assert_eq!(apply_trim(auto, t), wanted, "auto {auto}");
                }
                for later in 0..=100u8 {
                    assert!(apply_trim(later, t) <= 100);
                }
            }
        }
        assert_eq!(trim_for(0, 0), 0.0);
    }

    #[test]
    fn day_covers_midnight_to_midnight() {
        let d = day(&AutoSettings::default(), &place(1.29, 103.85), None, utc(2026, 12, 28, 5, 0));
        assert_eq!(d.levels.len(), 97);
        assert!((0.0..1.0).contains(&d.now));
        assert!(d.sunrise.is_some() && d.sunset.is_some());
        let polar = day(&AutoSettings::default(), &place(80.0, 0.0), None, utc(2026, 12, 21, 12, 0));
        assert!(polar.sunrise.is_none());
    }
}
