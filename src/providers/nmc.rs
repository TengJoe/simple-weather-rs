use crate::config::AppConfig;
use crate::model::WeatherSnapshot;
use crate::providers::warnings::{extract_china_city_stems, is_mainland_china};
use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use std::time::Duration;

const NMC_AUTOCOMPLETE_URL: &str = "https://www.nmc.cn/essearch/api/autocomplete";
const NMC_WEATHER_URL: &str = "https://www.nmc.cn/rest/weather";
const NMC_REFERER: &str = "https://www.nmc.cn/";
const NMC_BROWSER_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Maximum geographic distance (in degrees, ~70 km) allowed when matching
/// an NMC station candidate to the configured coordinates.
const MAX_STATION_DIST_DEG: f64 = 0.65;

/// Maximum age (seconds) of an NMC ground observation to trust for live calibration.
const MAX_OBS_AGE_SECS: i64 = 3 * 3600;

/// Maximum absolute temperature correction (°C) applied to protect against bad sensors.
const MAX_TEMP_DELTA_C: f64 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub struct NmcObservation {
    pub station_id: String,
    pub station_city: String,
    pub publish_time_iso: Option<String>,
    pub publish_unix: Option<i64>,
    pub temp_c: f64,
    pub feels_like_c: Option<f64>,
    pub humidity_percent: Option<u8>,
    pub wind_speed_kmh: Option<f64>,
    pub wind_dir_deg: Option<u16>,
    pub rain_mm: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct NmcAutocompleteResp {
    #[serde(default)]
    code: i32,
    #[serde(default)]
    data: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct NmcWeatherResp {
    #[serde(default)]
    code: i32,
    data: Option<NmcWeatherData>,
}

#[derive(Debug, Deserialize)]
struct NmcWeatherData {
    real: Option<NmcReal>,
}

#[derive(Debug, Deserialize)]
struct NmcReal {
    station: Option<NmcStation>,
    #[serde(default)]
    publish_time: String,
    weather: Option<NmcRealWeather>,
    wind: Option<NmcRealWind>,
}

#[derive(Debug, Deserialize)]
struct NmcStation {
    #[serde(default)]
    code: String,
    #[serde(default)]
    city: String,
}

#[derive(Debug, Deserialize)]
struct NmcRealWeather {
    temperature: Option<f64>,
    feelst: Option<f64>,
    humidity: Option<f64>,
    rain: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct NmcRealWind {
    degree: Option<f64>,
    speed: Option<f64>,
}

fn build_nmc_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .user_agent(NMC_BROWSER_UA)
        .build()
}

fn valid_nmc_num(val: Option<f64>, min: f64, max: f64) -> Option<f64> {
    val.filter(|v| v.is_finite() && *v < 900.0 && *v >= min && *v <= max)
}

fn parse_nmc_publish_time(raw: &str) -> (Option<String>, Option<i64>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let naive = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S"));
    match naive {
        Ok(dt) => {
            let iso = dt.format("%Y-%m-%dT%H:%M").to_string();
            let unix = FixedOffset::east_opt(8 * 3600)
                .and_then(|tz| tz.from_local_datetime(&dt).single())
                .map(|d: DateTime<FixedOffset>| d.timestamp());
            (Some(iso), unix)
        }
        Err(_) => (None, None),
    }
}

/// Pick the closest NMC station from autocomplete entries ("code|city|province|url|lon|lat").
pub fn select_nearest_station(
    entries: &[String],
    target_lat: f64,
    target_lon: f64,
) -> Option<String> {
    let cos_lat = target_lat.to_radians().cos().abs().max(0.2);
    let mut best: Option<(f64, String)> = None;
    for raw in entries {
        let parts: Vec<&str> = raw.split('|').collect();
        if parts.len() < 6 {
            continue;
        }
        let code = parts[0].trim();
        if code.is_empty() {
            continue;
        }
        let Ok(lon) = parts[parts.len() - 2].trim().parse::<f64>() else {
            continue;
        };
        let Ok(lat) = parts[parts.len() - 1].trim().parse::<f64>() else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() {
            continue;
        }
        let dlat = lat - target_lat;
        let dlon = (lon - target_lon) * cos_lat;
        let dist = (dlat * dlat + dlon * dlon).sqrt();
        if dist > MAX_STATION_DIST_DEG {
            continue;
        }
        if best.as_ref().is_none_or(|(best_d, _)| dist < *best_d) {
            best = Some((dist, code.to_string()));
        }
    }
    best.map(|(_, code)| code)
}

pub fn parse_station_observation(json_str: &str, now_unix: i64) -> Option<NmcObservation> {
    let parsed: NmcWeatherResp = serde_json::from_str(json_str).ok()?;
    if parsed.code != 0 {
        return None;
    }
    let real = parsed.data?.real?;
    let weather = real.weather?;
    let temp_c = valid_nmc_num(weather.temperature, -80.0, 65.0)?;

    let (publish_time_iso, publish_unix) = parse_nmc_publish_time(&real.publish_time);
    if let Some(ts) = publish_unix {
        let age = now_unix - ts;
        if !(-1800..=MAX_OBS_AGE_SECS).contains(&age) {
            return None;
        }
    }

    let feels_like_c = valid_nmc_num(weather.feelst, -90.0, 75.0);
    let humidity_percent =
        valid_nmc_num(weather.humidity, 0.0, 100.0).map(|h| h.round().clamp(0.0, 100.0) as u8);
    let rain_mm = valid_nmc_num(weather.rain, 0.0, 500.0);

    let wind_speed_kmh = real
        .wind
        .as_ref()
        .and_then(|w| valid_nmc_num(w.speed, 0.0, 80.0))
        .map(|ms| ((ms * 3.6) * 10.0).round() / 10.0);
    let wind_dir_deg = real
        .wind
        .as_ref()
        .and_then(|w| valid_nmc_num(w.degree, 0.0, 360.0))
        .map(|d| d.round().clamp(0.0, 360.0) as u16);

    let (station_id, station_city) = match real.station {
        Some(st) => (st.code, st.city),
        None => (String::new(), String::new()),
    };

    Some(NmcObservation {
        station_id,
        station_city,
        publish_time_iso,
        publish_unix,
        temp_c,
        feels_like_c,
        humidity_percent,
        wind_speed_kmh,
        wind_dir_deg,
        rain_mm,
    })
}

/// Best-effort fetch of live CMA ground-station observation for Mainland China cities.
/// Returns `None` outside Mainland China or on any network/matching failure.
pub fn fetch_ground_observation(cfg: &AppConfig) -> Option<NmcObservation> {
    if !is_mainland_china(cfg) {
        return None;
    }
    let stems = extract_china_city_stems(cfg);
    // Prefer the shortest clean stem (>= 2 chars, e.g. "杭州" over "杭州市") so
    // autocomplete returns both municipal and surrounding stations for distance ranking.
    let query = stems
        .iter()
        .min_by_key(|s| s.chars().count())
        .map(String::as_str)?;

    let agent = build_nmc_agent();
    let ac_resp = agent
        .get(NMC_AUTOCOMPLETE_URL)
        .set("Referer", NMC_REFERER)
        .query("q", query)
        .query("limit", "10")
        .call()
        .ok()?;
    let ac_body = ac_resp.into_string().ok()?;
    let ac: NmcAutocompleteResp = serde_json::from_str(&ac_body).ok()?;
    if ac.code != 0 || ac.data.is_empty() {
        return None;
    }

    let station_id = select_nearest_station(&ac.data, cfg.latitude, cfg.longitude)?;
    let wx_resp = agent
        .get(NMC_WEATHER_URL)
        .set("Referer", NMC_REFERER)
        .query("stationid", &station_id)
        .call()
        .ok()?;
    let wx_body = wx_resp.into_string().ok()?;
    parse_station_observation(&wx_body, Utc::now().timestamp())
}

/// Calibrate an Open-Meteo model snapshot against live CMA ground-station telemetry.
/// Applies physically bounded bias correction to `current`, smoothly blends the next
/// 6 hourly slots so the sparkline has no discontinuity, and keeps today's min/max consistent.
pub fn apply_ground_calibration(snap: &mut WeatherSnapshot, obs: &NmcObservation) {
    let raw_delta = obs.temp_c - snap.current.temp_c;
    if !raw_delta.is_finite() {
        return;
    }
    let bounded_delta = raw_delta.clamp(-MAX_TEMP_DELTA_C, MAX_TEMP_DELTA_C);

    snap.current.temp_c = obs.temp_c;
    if let Some(feels) = obs.feels_like_c {
        snap.current.feels_like_c = feels;
    } else if snap.current.feels_like_c.is_finite() {
        snap.current.feels_like_c =
            ((snap.current.feels_like_c + bounded_delta) * 10.0).round() / 10.0;
    }
    if let Some(hum) = obs.humidity_percent {
        snap.current.humidity_percent = hum;
    }
    if let Some(ws) = obs.wind_speed_kmh {
        snap.current.wind_speed_kmh = ws;
        if snap.current.wind_gusts_kmh < ws {
            snap.current.wind_gusts_kmh = ws;
        }
    }
    if let Some(deg) = obs.wind_dir_deg {
        snap.current.wind_dir_deg = deg;
    }
    if let Some(rain) = obs.rain_mm {
        if rain > snap.current.precipitation_mm {
            snap.current.precipitation_mm = rain;
        }
    }

    // Smoothly decay the model temperature bias over the first 7 hourly points
    // so near-term trend matches observed ground temperature without distorting later days.
    const DECAY: [f64; 7] = [1.0, 0.85, 0.70, 0.55, 0.40, 0.25, 0.12];
    for (idx, weight) in DECAY.iter().enumerate() {
        if let Some(slot) = snap.hourly.get_mut(idx) {
            if slot.temp_c.is_finite() {
                slot.temp_c = ((slot.temp_c + bounded_delta * weight) * 10.0).round() / 10.0;
            }
        }
    }

    if let Some(today) = snap.daily.first_mut() {
        if today.temp_min_c.is_finite() {
            today.temp_min_c = today.temp_min_c.min(obs.temp_c);
        }
        if today.temp_max_c.is_finite() {
            today.temp_max_c = today.temp_max_c.max(obs.temp_c);
        }
    }

    if let Some(iso) = &obs.publish_time_iso {
        snap.observed_at = iso.clone();
    }
    snap.provider_label = "Open-Meteo · NMC".to_string();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CurrentWeather, DailyPoint, HourlyPoint, ProviderKind};

    #[test]
    fn selects_nearest_station_within_radius_and_rejects_far_homonyms() {
        let entries = vec![
            "hzSub|杭州|浙江省|/AZJ/hangzhou.html|120.30|30.35".to_string(),
            "hzMain|杭州市|浙江省|/AZJ/hangzhoushi.html|120.16|30.27".to_string(),
            "ZZNyr|常熟|江苏省|/AJS/changshu.html|120.79|31.66".to_string(),
        ];
        let picked = select_nearest_station(&entries, 30.2741, 120.1551);
        assert_eq!(picked.as_deref(), Some("hzMain"));

        // Far away coordinates must not match any Hangzhou station
        let none = select_nearest_station(&entries, 39.9042, 116.4074);
        assert_eq!(none, None);
    }

    #[test]
    fn parses_real_nmc_json_and_ignores_9999_sentinels() {
        let json = r#"{
            "code": 0,
            "data": {
                "real": {
                    "station": {"code": "hzMain", "city": "杭州市"},
                    "publish_time": "2026-12-08 16:20",
                    "weather": {
                        "temperature": 3.9,
                        "feelst": 0.1,
                        "humidity": 93.0,
                        "rain": 0.0,
                        "airpressure": 9999.0
                    },
                    "wind": {"degree": 342.0, "speed": 4.4}
                }
            }
        }"#;
        let now_unix = parse_nmc_publish_time("2026-12-08 16:45").1.unwrap();
        let obs = parse_station_observation(json, now_unix).expect("valid NMC observation");
        assert_eq!(obs.station_id, "hzMain");
        assert!((obs.temp_c - 3.9).abs() < 1e-6);
        assert_eq!(obs.feels_like_c, Some(0.1));
        assert_eq!(obs.humidity_percent, Some(93));
        assert_eq!(obs.wind_speed_kmh, Some(15.8));
        assert_eq!(obs.wind_dir_deg, Some(342));
        assert_eq!(obs.publish_time_iso.as_deref(), Some("2026-12-08T16:20"));

        // Reject stale station data (> 3h old)
        let stale_now = now_unix + 4 * 3600;
        assert!(parse_station_observation(json, stale_now).is_none());
    }

    #[test]
    fn calibration_updates_current_blends_hourly_and_clamps_today_range() {
        let mut snap = WeatherSnapshot {
            schema_version: 2,
            fetched_at_unix: 1_796_719_000,
            observed_at: "2026-12-08T16:30".into(),
            provider: ProviderKind::OpenMeteo,
            provider_label: "Open-Meteo".into(),
            city: "杭州市".into(),
            city_zh: Some("杭州市".into()),
            city_en: Some("Hangzhou".into()),
            latitude: 30.27,
            longitude: 120.15,
            current: CurrentWeather {
                temp_c: 6.3,
                feels_like_c: 2.1,
                humidity_percent: 77,
                wind_speed_kmh: 16.7,
                wind_gusts_kmh: 38.9,
                wind_dir_deg: 330,
                pressure_hpa: 1021.9,
                precipitation_mm: 0.0,
                precip_prob_percent: Some(0),
                cloud_cover_percent: 100,
                uv_index: 0.5,
                dew_point_c: Some(2.5),
                visibility_km: Some(10.0),
                sunrise: Some("07:07".into()),
                sunset: Some("17:32".into()),
                is_night: false,
                condition_text: "阴".into(),
                icon_name: "weather-overcast-symbolic".into(),
                weather_code: Some(3),
                uv_index_max: Some(1.0),
                air_quality: None,
            },
            hourly: vec![
                HourlyPoint {
                    time_iso: "2026-12-08T17:00".into(),
                    label: "17:00".into(),
                    temp_c: 6.2,
                    precip_prob_percent: 0,
                    is_night: false,
                    condition_text: "阴".into(),
                    icon_name: "weather-overcast-symbolic".into(),
                },
                HourlyPoint {
                    time_iso: "2026-12-08T18:00".into(),
                    label: "18:00".into(),
                    temp_c: 5.8,
                    precip_prob_percent: 0,
                    is_night: true,
                    condition_text: "阴".into(),
                    icon_name: "weather-overcast-symbolic".into(),
                },
            ],
            daily: vec![DailyPoint {
                date: "2026-12-08".into(),
                temp_min_c: 5.4,
                temp_max_c: 7.7,
                precip_prob_percent: 86,
                condition_text: "毛毛雨".into(),
                icon_name: "weather-showers-scattered-symbolic".into(),
            }],
            saved_locations: vec![],
            active_location_index: None,
            official_warnings: vec![],
        };

        let obs = NmcObservation {
            station_id: "hzMain".into(),
            station_city: "杭州市".into(),
            publish_time_iso: Some("2026-12-08T16:20".into()),
            publish_unix: Some(1_796_718_000),
            temp_c: 3.9,
            feels_like_c: Some(0.1),
            humidity_percent: Some(93),
            wind_speed_kmh: Some(15.8),
            wind_dir_deg: Some(342),
            rain_mm: Some(0.0),
        };

        apply_ground_calibration(&mut snap, &obs);
        assert!((snap.current.temp_c - 3.9).abs() < 1e-6);
        assert!((snap.current.feels_like_c - 0.1).abs() < 1e-6);
        assert_eq!(snap.current.humidity_percent, 93);
        assert!((snap.hourly[0].temp_c - 3.8).abs() < 1e-6);
        assert!((snap.hourly[1].temp_c - 3.8).abs() < 1e-6);
        assert!((snap.daily[0].temp_min_c - 3.9).abs() < 1e-6);
        assert_eq!(snap.provider_label, "Open-Meteo · NMC");
    }
}
