//! The weather where the PC is. Windows says where that is (if the user allows it) and
//! Open-Meteo, free and without an account, says how it is there.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kraken_core::info;
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, HWND};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{Error, Result};

use crate::{WM_WEATHER, post, web};

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub degrees: i32,
    pub feels: i32,
    pub humidity: i32,
    /// km/h.
    pub wind: i32,
    pub code: u32,
    pub day: bool,
    /// It rains now or the forecast says it will within the hour.
    pub rain_soon: bool,
}

impl Weather {
    /// The picture and the words for it.
    pub fn look(&self) -> (&'static str, &'static str) {
        match (self.code, self.day) {
            (0, true) => ("☀️", "Céu limpo"),
            (0, false) => ("🌙", "Céu limpo"),
            (1, true) => ("🌤️", "Quase limpo"),
            (2, true) => ("⛅", "Sol entre nuvens"),
            (1 | 2, false) => ("☁️", "Algumas nuvens"),
            (3, _) => ("☁️", "Nublado"),
            (45 | 48, _) => ("🌫️", "Neblina"),
            (51..=57, _) => ("🌧️", "Garoa"),
            (61 | 80, true) => ("🌦️", "Chuva fraca"),
            (61 | 80, false) => ("🌧️", "Chuva fraca"),
            (63 | 81, _) => ("🌧️", "Chuva"),
            (65..=67 | 82, _) => ("🌧️", "Chuva forte"),
            (71..=77 | 85 | 86, _) => ("🌨️", "Neve"),
            (95..=99, _) => ("⛈️", "Tempestade"),
            _ => ("🌡️", "Tempo agora"),
        }
    }
}

static NOW: Mutex<Option<Weather>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn now() -> Option<Weather> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Asks in the background and posts `WM_WEATHER`; wParam is 1 if it worked.
pub fn ask(tell: HWND) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let tell = tell.0 as isize;
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let got = fetch();
        match &got {
            Ok(w) => *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(w.clone()),
            Err(e) => info!("ilha: sem o clima ({e})"),
        }
        BUSY.store(false, Ordering::Release);
        post(tell, WM_WEATHER, got.is_ok() as usize);
        if com {
            CoUninitialize();
        }
    });
}

fn fetch() -> Result<Weather> {
    if Geolocator::RequestAccessAsync()?.join()? != GeolocationAccessStatus::Allowed {
        return Err(Error::new(E_ACCESSDENIED, "localização não permitida"));
    }
    let place = Geolocator::new()?.GetGeopositionAsync()?.join()?;
    let p = place.Coordinate()?.Point()?.Position()?;
    at(p.Latitude, p.Longitude)
}

fn at(latitude: f64, longitude: f64) -> Result<Weather> {
    // One decimal is about 10 km: enough for the weather, and it does not say where the house is.
    let path = format!(
        "/v1/forecast?latitude={latitude:.1}&longitude={longitude:.1}&current=temperature_2m,\
         relative_humidity_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
         &minutely_15=precipitation&forecast_minutely_15=4"
    );
    let text = web::get("api.open-meteo.com", &path)?;
    parse(&text).ok_or_else(|| Error::new(E_FAIL, "resposta estranha"))
}

fn parse(text: &str) -> Option<Weather> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let now = v.get("current")?;
    let n = |k: &str| now.get(k)?.as_f64().map(|v| v.round() as i32);
    let code = n("weather_code")? as u32;
    // Drizzle, rain, showers and storms; and any quarter of an hour of the next hour with rain.
    let raining = matches!(code, 51..=67 | 80..=82 | 95..=99);
    let coming = v
        .pointer("/minutely_15/precipitation")
        .and_then(|p| p.as_array())
        .is_some_and(|p| p.iter().any(|mm| mm.as_f64().is_some_and(|mm| mm >= 0.1)));
    Some(Weather {
        degrees: n("temperature_2m")?,
        feels: n("apparent_temperature")?,
        humidity: n("relative_humidity_2m")?,
        wind: n("wind_speed_10m")?,
        code,
        day: n("is_day")? == 1,
        rain_soon: raining || coming,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "precisa de internet"]
    fn brasilia_has_weather() {
        println!("{:?}", at(-15.8, -47.9).unwrap());
    }

    #[test]
    fn reads_the_answer() {
        let w = parse(
            r#"{"current":{"temperature_2m":24.6,"relative_humidity_2m":79,
            "apparent_temperature":27.1,"is_day":1,"weather_code":80,"wind_speed_10m":13.2}}"#,
        )
        .unwrap();
        assert_eq!((w.degrees, w.feels, w.humidity, w.wind), (25, 27, 79, 13));
        assert_eq!(w.look().1, "Chuva fraca");
        assert!(w.rain_soon);
        assert_eq!(parse("{}"), None);
    }

    #[test]
    fn rain_is_now_or_in_the_next_hour() {
        let at = |code: u32, mm: &str| {
            let text = format!(
                r#"{{"current":{{"temperature_2m":20,"relative_humidity_2m":50,
                "apparent_temperature":20,"is_day":1,"weather_code":{code},"wind_speed_10m":5}},
                "minutely_15":{{"precipitation":[{mm}]}}}}"#
            );
            parse(&text).unwrap().rain_soon
        };
        assert!(!at(2, "0.0,0.0,0.0,0.0"));
        assert!(at(2, "0.0,0.0,0.3,0.0"));
        assert!(at(63, "0.0,0.0,0.0,0.0"));
        assert!(!at(2, "0.0,0.05,0.0,0.0"));
    }
}
