//! Hourly cloud cover from Open-Meteo, which needs no key and no account.

use crate::auto::Place;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hour {
    pub unix: i64,
    pub cloud: f64,
    /// WMO weather code.
    pub code: u16,
}

impl Hour {
    /// How much of the daylight gets through, 0..1.
    pub fn dimming(&self) -> f64 {
        let cloud = (self.cloud / 100.0).clamp(0.0, 1.0);
        let through = 1.0 - 0.40 * cloud * cloud;
        // Fog, rain, snow and storms are darker than plain overcast.
        if self.code >= 45 {
            through * 0.8
        } else {
            through
        }
    }

    pub fn label(&self) -> &'static str {
        match self.code {
            0 => "Clear",
            1 => "Mostly clear",
            2 => "Partly cloudy",
            3 => "Overcast",
            45..=48 => "Fog",
            51..=57 => "Drizzle",
            61..=67 => "Rain",
            71..=77 => "Snow",
            80..=82 => "Showers",
            85..=86 => "Snow showers",
            95..=99 => "Thunderstorm",
            _ => "Cloudy",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forecast {
    pub hours: Vec<Hour>,
}

impl Forecast {
    /// Weather at a moment, blending cloud cover between the two nearest
    /// hours. `None` outside the forecast, so stale data is never used.
    pub fn at(&self, unix: i64) -> Option<Hour> {
        let next = self.hours.partition_point(|h| h.unix <= unix);
        let a = *self.hours.get(next.checked_sub(1)?)?;
        if unix - a.unix >= 3600 {
            return None;
        }
        let Some(b) = self.hours.get(next) else { return Some(a) };
        let t = (unix - a.unix) as f64 / (b.unix - a.unix).max(1) as f64;
        Some(Hour { unix, cloud: a.cloud + (b.cloud - a.cloud) * t, code: a.code })
    }
}

/// Where the weather comes from; tests point this at a local server.
#[derive(Debug, Clone)]
pub struct Client {
    forecast_url: String,
    search_url: String,
}

impl Default for Client {
    fn default() -> Self {
        Self {
            forecast_url: "https://api.open-meteo.com/v1/forecast".into(),
            search_url: "https://geocoding-api.open-meteo.com/v1/search".into(),
        }
    }
}

#[derive(Deserialize)]
struct ForecastReply {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    cloud_cover: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
}

#[derive(Deserialize)]
struct SearchReply {
    #[serde(default)]
    results: Vec<SearchHit>,
}

#[derive(Deserialize)]
struct SearchHit {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub detail: String,
    pub place: Place,
}

impl Client {
    pub fn at(base: &str) -> Self {
        Self { forecast_url: format!("{base}/forecast"), search_url: format!("{base}/search") }
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .build()
            .into()
    }

    pub fn forecast(&self, place: &Place) -> Result<Forecast, String> {
        // One decimal is about 11 km: enough for clouds, and it does not give
        // away where exactly the computer is.
        let reply: ForecastReply = Self::agent()
            .get(&self.forecast_url)
            .query("latitude", format!("{:.1}", place.lat))
            .query("longitude", format!("{:.1}", place.lon))
            .query("hourly", "cloud_cover,weather_code")
            .query("past_days", "1")
            .query("forecast_days", "3")
            .query("timeformat", "unixtime")
            .query("timezone", "GMT")
            .call()
            .and_then(|mut r| r.body_mut().read_json())
            .map_err(|e| e.to_string())?;
        let h = reply.hourly;
        let hours: Vec<Hour> = h
            .time
            .iter()
            .zip(h.cloud_cover)
            .zip(h.weather_code)
            .filter_map(|((t, cloud), code)| Some(Hour { unix: *t, cloud: cloud?, code: code? }))
            .collect();
        if hours.is_empty() {
            Err("the forecast was empty".into())
        } else {
            Ok(Forecast { hours })
        }
    }

    pub fn search(&self, name: &str) -> Result<Vec<Hit>, String> {
        let reply: SearchReply = Self::agent()
            .get(&self.search_url)
            .query("name", name)
            .query("count", "5")
            .call()
            .and_then(|mut r| r.body_mut().read_json())
            .map_err(|e| e.to_string())?;
        Ok(reply
            .results
            .into_iter()
            .map(|h| Hit {
                detail: [h.admin1, h.country]
                    .into_iter()
                    .flatten()
                    .filter(|s| *s != h.name)
                    .collect::<Vec<_>>()
                    .join(", "),
                place: Place { name: h.name, lat: h.latitude, lon: h.longitude },
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn serve(body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap();
            write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&buf[..n]).lines().next().unwrap().to_string()
        });
        (base, handle)
    }

    #[test]
    fn reads_a_forecast_and_skips_gaps() {
        let (base, request) =
            serve(r#"{"hourly":{"time":[3600,7200,10800],"cloud_cover":[0,100,null],"weather_code":[0,61,3]}}"#);
        let place = Place { name: String::new(), lat: 1.28967, lon: 103.85007 };
        let f = Client::at(&base).forecast(&place).unwrap();
        assert_eq!(f.hours.len(), 2);
        assert_eq!(f.at(5400).unwrap().cloud, 50.0);
        assert_eq!(f.at(7300).unwrap().label(), "Rain");
        assert!(f.at(3599).is_none() && f.at(10800).is_none());
        let line = request.join().unwrap();
        assert!(line.contains("latitude=1.3&longitude=103.9"), "{line}");
    }

    #[test]
    fn finds_places_and_survives_no_match() {
        let (base, _h) = serve(
            r#"{"results":[{"name":"Singapore","latitude":1.28967,"longitude":103.85007,"country":"Singapore"},{"name":"Delft","latitude":52.0,"longitude":4.36,"admin1":"South Holland","country":"Netherlands"}]}"#,
        );
        let hits = Client::at(&base).search("x").unwrap();
        assert_eq!(hits[0].detail, "");
        assert_eq!(hits[1].detail, "South Holland, Netherlands");
        let (base, _h) = serve(r#"{"generationtime_ms":0.5}"#);
        assert!(Client::at(&base).search("zzzz").unwrap().is_empty());
    }

    /// Talks to the real service: `cargo test -- --ignored live`.
    #[test]
    #[ignore]
    fn live_service_still_speaks_the_same_format() {
        let c = Client::default();
        let hits = c.search("Singapore").unwrap();
        let f = c.forecast(&hits[0].place).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!(f.at(now).is_some());
        assert!(f.at(now - 86000).is_some());
    }
}
