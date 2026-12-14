use crate::config::AppConfig;
use crate::model::{
    AirQuality, CityCandidate, CurrentWeather, DailyPoint, HourlyPoint, ProviderKind, WeatherIcon,
    WeatherSnapshot,
};
use crate::providers::ProviderError;
use chrono::Utc;
use serde::Deserialize;

const ENDPOINT: &str = "https://api.open-meteo.com/v1/forecast";
const AIR_QUALITY_ENDPOINT: &str = "https://air-quality-api.open-meteo.com/v1/air-quality";
const GEOCODE_ENDPOINT: &str = "https://geocoding-api.open-meteo.com/v1/search";

#[derive(Debug, Deserialize)]
struct OmResponse {
    current: OmCurrent,
    daily: OmDaily,
    hourly: OmHourly,
}

#[derive(Debug, Deserialize)]
struct OmCurrent {
    time: String,
    temperature_2m: f64,
    #[serde(default)]
    apparent_temperature: Option<f64>,
    #[serde(default)]
    relative_humidity_2m: Option<f64>,
    #[serde(default)]
    pressure_msl: Option<f64>,
    #[serde(default)]
    wind_speed_10m: Option<f64>,
    #[serde(default)]
    wind_gusts_10m: Option<f64>,
    #[serde(default)]
    wind_direction_10m: Option<f64>,
    #[serde(default)]
    precipitation: Option<f64>,
    #[serde(default)]
    cloud_cover: Option<f64>,
    #[serde(default)]
    dew_point_2m: Option<f64>,
    #[serde(default)]
    visibility: Option<f64>,
    #[serde(default)]
    weather_code: Option<u16>,
    #[serde(default)]
    is_day: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct OmDaily {
    time: Vec<String>,
    weather_code: Vec<Option<u16>>,
    temperature_2m_min: Vec<Option<f64>>,
    temperature_2m_max: Vec<Option<f64>>,
    #[serde(default)]
    sunrise: Vec<Option<String>>,
    #[serde(default)]
    sunset: Vec<Option<String>>,
    #[serde(default)]
    precipitation_probability_max: Vec<Option<u8>>,
    #[serde(default)]
    uv_index_max: Vec<Option<f64>>,
    #[serde(default)]
    cloud_cover_mean: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_sum: Vec<Option<f64>>,
}

#[derive(Debug, Deserialize)]
struct OmHourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
    #[serde(default)]
    precipitation_probability: Vec<Option<u8>>,
    #[serde(default)]
    is_day: Vec<Option<u8>>,
    #[serde(default)]
    cloud_cover: Vec<Option<f64>>,
    #[serde(default)]
    precipitation: Vec<Option<f64>>,
    #[serde(default)]
    uv_index: Vec<Option<f64>>,
}

#[derive(Debug, Deserialize)]
struct OmAirQualityResponse {
    current: Option<OmAirQualityCurrent>,
}

#[derive(Debug, Deserialize)]
struct OmAirQualityCurrent {
    us_aqi: Option<f64>,
    pm2_5: Option<f64>,
    pm10: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct GeoResponse {
    #[serde(default)]
    results: Vec<GeoResult>,
}

#[derive(Debug, Deserialize)]
struct GeoResult {
    name: String,
    #[serde(default)]
    admin1: Option<String>,
    #[serde(default)]
    country: Option<String>,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    population: Option<u64>,
}

fn query_geocode(
    agent: &ureq::Agent,
    name: &str,
    count: &str,
    lang: &str,
) -> Result<Vec<GeoResult>, ProviderError> {
    let resp = agent
        .get(GEOCODE_ENDPOINT)
        .query("name", name)
        .query("count", count)
        .query("language", lang)
        .query("format", "json")
        .call()?;
    let body = resp.into_string()?;
    let geo: GeoResponse = serde_json::from_str(&body)
        .map_err(|e| ProviderError::Fatal(format!("Geocoding JSON parse failed: {e}")))?;
    Ok(geo.results)
}

fn normalize_geo_lang(lang: &str) -> &'static str {
    if lang.trim().eq_ignore_ascii_case("en") {
        "en"
    } else {
        "zh"
    }
}

fn coord_key(lat: f64, lon: f64) -> (i64, i64) {
    ((lat * 100.0).round() as i64, (lon * 100.0).round() as i64)
}

fn search_city_single_lang(
    agent: &ureq::Agent,
    q: &str,
    lang: &str,
) -> Result<Vec<CityCandidate>, ProviderError> {
    let has_cjk = q.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let query_city_suffix = has_cjk && !q.ends_with(['市', '区', '县', '省']);

    if !query_city_suffix {
        let raw = query_geocode(agent, q, "12", lang)?;
        return Ok(rank_geocode_results(raw, lang));
    }

    let q_city = format!("{q}市");
    let (primary_res, extra_res) = std::thread::scope(|s| {
        let h1 = s.spawn(|| query_geocode(agent, q, "12", lang));
        let h2 = s.spawn(|| query_geocode(agent, &q_city, "5", lang));
        let r1 = h1
            .join()
            .unwrap_or_else(|_| Err(ProviderError::Fatal("geocode thread panicked".to_string())));
        let r2 = h2.join().unwrap_or_else(|_| {
            Err(ProviderError::Fatal(
                "geocode suffix thread panicked".to_string(),
            ))
        });
        (r1, r2)
    });

    let mut raw = primary_res?;
    if let Ok(extra) = extra_res {
        raw.extend(extra);
    }
    Ok(rank_geocode_results(raw, lang))
}

pub fn search_city(
    agent: &ureq::Agent,
    query: &str,
    lang: &str,
) -> Result<Vec<CityCandidate>, ProviderError> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let primary_lang = normalize_geo_lang(lang);
    let other_lang = if primary_lang == "en" { "zh" } else { "en" };

    let (primary_res, companion_res) = std::thread::scope(|s| {
        let h1 = s.spawn(|| search_city_single_lang(agent, q, primary_lang));
        let h2 = s.spawn(|| search_city_single_lang(agent, q, other_lang));
        let r1 = h1.join().unwrap_or_else(|_| {
            Err(ProviderError::Fatal(
                "geocode primary thread panicked".to_string(),
            ))
        });
        let r2 = h2.join().ok().and_then(Result::ok).unwrap_or_default();
        (r1, r2)
    });

    let mut out = primary_res?;
    if !companion_res.is_empty() {
        let map: std::collections::HashMap<(i64, i64), String> = companion_res
            .into_iter()
            .map(|c| (coord_key(c.latitude, c.longitude), c.name))
            .collect();
        for c in &mut out {
            if let Some(alt_name) = map.get(&coord_key(c.latitude, c.longitude)) {
                if primary_lang == "en" {
                    c.name_zh = Some(alt_name.clone());
                } else {
                    c.name_en = Some(alt_name.clone());
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
pub fn parse_geocode_response(json_str: &str) -> Result<Vec<CityCandidate>, String> {
    let geo: GeoResponse =
        serde_json::from_str(json_str).map_err(|e| format!("Geocoding JSON parse failed: {e}"))?;
    Ok(rank_geocode_results(geo.results, "zh"))
}

fn rank_geocode_results(mut raw: Vec<GeoResult>, lang: &str) -> Vec<CityCandidate> {
    raw.sort_by_key(|a| std::cmp::Reverse(a.population.unwrap_or(0)));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in raw {
        let key = coord_key(r.latitude, r.longitude);
        if !seen.insert(key) {
            continue;
        }
        let name = r.name;
        out.push(CityCandidate {
            name_zh: (lang == "zh").then(|| name.clone()),
            name_en: (lang == "en").then(|| name.clone()),
            name,
            admin1: r.admin1.unwrap_or_default(),
            country: r.country.unwrap_or_default(),
            latitude: r.latitude,
            longitude: r.longitude,
            timezone: r.timezone.unwrap_or_else(|| "auto".to_string()),
        });
    }
    out
}

pub(crate) fn fetch_air_quality(lat: &str, lon: &str, tz: &str) -> Option<AirQuality> {
    let aq_agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(3))
        .timeout(std::time::Duration::from_secs(5))
        .user_agent("simple-weather-rs/0.1.0 (+https://github.com/TengJoe/simple-weather-rs)")
        .build();
    let resp = aq_agent
        .get(AIR_QUALITY_ENDPOINT)
        .query("latitude", lat)
        .query("longitude", lon)
        .query("current", "us_aqi,pm2_5,pm10")
        .query("timezone", tz)
        .call()
        .ok()?;
    let body = resp.into_string().ok()?;
    parse_air_quality_response(&body)
}

pub fn parse_air_quality_response(json_str: &str) -> Option<AirQuality> {
    let parsed: OmAirQualityResponse = serde_json::from_str(json_str).ok()?;
    let cur = parsed.current?;
    let aqi = cur.us_aqi.filter(|v| v.is_finite() && *v >= 0.0)?;
    Some(AirQuality {
        aqi: aqi.round().clamp(0.0, 500.0) as u16,
        pm2_5: cur.pm2_5.filter(|v| v.is_finite() && *v >= 0.0),
        pm10: cur.pm10.filter(|v| v.is_finite() && *v >= 0.0),
    })
}

pub fn fetch(agent: &ureq::Agent, cfg: &AppConfig) -> Result<WeatherSnapshot, ProviderError> {
    let lat = format!("{:.4}", cfg.latitude);
    let lon = format!("{:.4}", cfg.longitude);
    let model = if cfg.open_meteo_model.trim().is_empty() {
        "best_match"
    } else {
        cfg.open_meteo_model.trim()
    };
    let tz = if cfg.timezone.trim().is_empty() {
        "auto"
    } else {
        cfg.timezone.trim()
    };

    let (forecast_res, aq_opt, warnings, nmc_obs) = std::thread::scope(|s| {
        let f_handle = s.spawn(|| -> Result<String, ProviderError> {
            let resp = agent
                .get(ENDPOINT)
                .query("latitude", &lat)
                .query("longitude", &lon)
                .query(
                    "current",
                    "temperature_2m,weather_code,is_day,relative_humidity_2m,apparent_temperature,pressure_msl,wind_speed_10m,wind_gusts_10m,wind_direction_10m,precipitation,cloud_cover,dew_point_2m,visibility",
                )
                .query(
                    "daily",
                    "sunrise,sunset,weather_code,temperature_2m_min,temperature_2m_max,precipitation_probability_max,uv_index_max,cloud_cover_mean,precipitation_sum",
                )
                .query(
                    "hourly",
                    "temperature_2m,weather_code,precipitation_probability,is_day,cloud_cover,precipitation,uv_index",
                )
                .query("forecast_hours", "28")
                .query("temperature_unit", "celsius")
                .query("wind_speed_unit", "kmh")
                .query("precipitation_unit", "mm")
                .query("models", model)
                .query("timezone", tz)
                .call()?;
            Ok(resp.into_string()?)
        });
        let aq_handle = s.spawn(|| fetch_air_quality(&lat, &lon, tz));
        let warn_handle = s.spawn(|| crate::providers::warnings::fetch_regional_warnings(cfg));
        let nmc_handle = s.spawn(|| crate::providers::nmc::fetch_ground_observation(cfg));
        let f = f_handle
            .join()
            .unwrap_or_else(|_| Err(ProviderError::Fatal("forecast thread panicked".to_string())));
        let aq = aq_handle.join().ok().flatten();
        let warns = warn_handle.join().unwrap_or_default();
        let obs = nmc_handle.join().ok().flatten();
        (f, aq, warns, obs)
    });

    let body = forecast_res?;
    let mut snap =
        parse_response(&body, cfg, Utc::now().timestamp()).map_err(ProviderError::Fatal)?;
    snap.current.air_quality = aq_opt;
    snap.official_warnings = warnings;
    if let Some(obs) = nmc_obs {
        crate::providers::nmc::apply_ground_calibration(&mut snap, &obs);
    }
    Ok(snap)
}

fn extract_hhmm(iso: &str) -> Option<String> {
    iso.split('T')
        .nth(1)
        .map(|s| s.chars().take(5).collect::<String>())
        .filter(|s| !s.is_empty())
}

pub fn parse_response(
    json_str: &str,
    cfg: &AppConfig,
    fetched_at_unix: i64,
) -> Result<WeatherSnapshot, String> {
    let data: OmResponse =
        serde_json::from_str(json_str).map_err(|e| format!("Open-Meteo JSON parse failed: {e}"))?;

    let cur = &data.current;
    let cur_weather_code = cur.weather_code.unwrap_or(2);
    let cur_cloud = cur.cloud_cover.unwrap_or(0.0);
    let cur_precip = cur.precipitation.unwrap_or(0.0);
    let is_night = cur.is_day.unwrap_or(1) == 0;
    let cur_code = fix_weather_code(cur_weather_code, cur_cloud, cur_precip);
    let (cur_text, cur_icon) = map_wmo_code(cur_code);

    let mut hourly = Vec::new();
    for (idx, time_iso) in data.hourly.time.iter().enumerate() {
        if *time_iso < cur.time {
            continue;
        }
        let temp_c = data
            .hourly
            .temperature_2m
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(cur.temperature_2m);
        let raw_code = data
            .hourly
            .weather_code
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(cur_weather_code);
        let h_cloud = data
            .hourly
            .cloud_cover
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(50.0);
        let h_precip = data
            .hourly
            .precipitation
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(0.0);
        let h_night = data.hourly.is_day.get(idx).and_then(|v| *v).unwrap_or(1) == 0;
        let h_prob = data
            .hourly
            .precipitation_probability
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(0);

        let fixed = fix_weather_code(raw_code, h_cloud, h_precip);
        let (text, icon) = map_wmo_code(fixed);
        let label = extract_hhmm(time_iso).unwrap_or_else(|| time_iso.clone());

        hourly.push(HourlyPoint {
            time_iso: time_iso.clone(),
            label,
            temp_c,
            precip_prob_percent: h_prob.min(100),
            is_night: h_night,
            condition_text: text.to_string(),
            icon_name: icon.symbolic_name(h_night).to_string(),
        });
    }

    let mut daily = Vec::new();
    for (idx, date) in data.daily.time.iter().enumerate() {
        let raw_code = data
            .daily
            .weather_code
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(cur_weather_code);
        let d_cloud = data
            .daily
            .cloud_cover_mean
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(50.0);
        let d_precip = data
            .daily
            .precipitation_sum
            .get(idx)
            .and_then(|v| *v)
            .unwrap_or(0.0);
        let fixed = fix_weather_code(raw_code, d_cloud, d_precip);
        let (text, icon) = map_wmo_code(fixed);

        daily.push(DailyPoint {
            date: date.clone(),
            temp_min_c: data
                .daily
                .temperature_2m_min
                .get(idx)
                .and_then(|v| *v)
                .unwrap_or(cur.temperature_2m),
            temp_max_c: data
                .daily
                .temperature_2m_max
                .get(idx)
                .and_then(|v| *v)
                .unwrap_or(cur.temperature_2m),
            precip_prob_percent: data
                .daily
                .precipitation_probability_max
                .get(idx)
                .and_then(|v| *v)
                .unwrap_or(0)
                .min(100),
            condition_text: text.to_string(),
            icon_name: icon.symbolic_name(false).to_string(),
        });
    }

    let current_hour_idx = data
        .hourly
        .time
        .iter()
        .enumerate()
        .rfind(|(_, t)| t.as_str() <= cur.time.as_str())
        .map(|(idx, _)| idx)
        .or_else(|| (!data.hourly.time.is_empty()).then_some(0));

    let cur_precip_prob = current_hour_idx
        .and_then(|idx| {
            data.hourly
                .precipitation_probability
                .get(idx)
                .and_then(|v| *v)
        })
        .map(|p| p.min(100))
        .or_else(|| hourly.first().map(|h| h.precip_prob_percent));
    let uv_index_max = data.daily.uv_index_max.first().and_then(|v| *v);
    // Prefer real-time current-hour UV over today's noon peak so nighttime does
    // not display a midday UV rating. Fall back to daily max if hourly UV is absent.
    let current_hour_uv =
        current_hour_idx.and_then(|idx| data.hourly.uv_index.get(idx).and_then(|v| *v));
    let uv_index = current_hour_uv.or(uv_index_max).unwrap_or(0.0).max(0.0);

    let sunrise = data
        .daily
        .sunrise
        .first()
        .and_then(|s| s.as_deref())
        .and_then(extract_hhmm);
    let sunset = data
        .daily
        .sunset
        .first()
        .and_then(|s| s.as_deref())
        .and_then(extract_hhmm);
    let visibility_km = cur.visibility.map(|m| (m / 1000.0).max(0.0));
    let wind_speed = cur.wind_speed_10m.unwrap_or(0.0);

    Ok(WeatherSnapshot {
        schema_version: 2,
        fetched_at_unix,
        observed_at: cur.time.clone(),
        provider: ProviderKind::OpenMeteo,
        provider_label: ProviderKind::OpenMeteo.display_name().to_string(),
        city: cfg.city.clone(),
        city_zh: cfg.city_zh.clone(),
        city_en: cfg.city_en.clone(),
        latitude: cfg.latitude,
        longitude: cfg.longitude,
        current: CurrentWeather {
            temp_c: cur.temperature_2m,
            feels_like_c: cur.apparent_temperature.unwrap_or(cur.temperature_2m),
            humidity_percent: cur
                .relative_humidity_2m
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, 100.0) as u8,
            wind_speed_kmh: wind_speed,
            wind_gusts_kmh: cur.wind_gusts_10m.unwrap_or(wind_speed),
            wind_dir_deg: cur
                .wind_direction_10m
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, 360.0) as u16,
            pressure_hpa: cur.pressure_msl.unwrap_or(0.0),
            precipitation_mm: cur_precip,
            precip_prob_percent: cur_precip_prob,
            cloud_cover_percent: cur_cloud.round().clamp(0.0, 100.0) as u8,
            uv_index,
            dew_point_c: cur.dew_point_2m,
            visibility_km,
            sunrise,
            sunset,
            is_night,
            condition_text: cur_text.to_string(),
            icon_name: cur_icon.symbolic_name(is_night).to_string(),
            weather_code: Some(cur_code),
            uv_index_max,
            air_quality: None,
        },
        hourly,
        daily,
        saved_locations: Vec::new(),
        active_location_index: None,
        official_warnings: Vec::new(),
    })
}

/// Compensate for Open-Meteo issue #812 (high CAPE false thunderstorm on clear days).
pub fn fix_weather_code(code: u16, cloud_cover_pct: f64, precip_mm: f64) -> u16 {
    if code == 95 && cloud_cover_pct < 40.0 && precip_mm < 2.54 {
        if cloud_cover_pct >= 20.0 {
            1
        } else {
            0
        }
    } else {
        code
    }
}

pub fn map_wmo_code(code: u16) -> (&'static str, WeatherIcon) {
    match code {
        0 => ("晴", WeatherIcon::Clear),
        1 => ("晴间少云", WeatherIcon::Clear),
        2 => ("多云", WeatherIcon::FewClouds),
        3 => ("阴", WeatherIcon::Overcast),
        45 | 48 => ("雾", WeatherIcon::Fog),
        51 | 53 | 55 => ("毛毛雨", WeatherIcon::ShowersScattered),
        56 | 57 | 66 | 67 => ("冻雨", WeatherIcon::Showers),
        61 | 80 => ("小雨", WeatherIcon::ShowersScattered),
        63 | 81 => ("中雨", WeatherIcon::Showers),
        65 | 82 => ("大雨", WeatherIcon::Showers),
        71 | 73 | 75 | 77 | 85 | 86 => ("雪", WeatherIcon::Snow),
        95 => ("雷阵雨", WeatherIcon::Storm),
        96 | 99 => ("冰雹雷暴", WeatherIcon::Storm),
        _ => ("多云", WeatherIcon::FewClouds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OM: &str = r#"{
        "current": {
            "time": "2026-12-03T20:30",
            "temperature_2m": 13.4,
            "apparent_temperature": 11.8,
            "relative_humidity_2m": 68,
            "pressure_msl": 1021.5,
            "wind_speed_10m": 9.2,
            "wind_gusts_10m": 18.5,
            "wind_direction_10m": 315,
            "precipitation": 0.0,
            "cloud_cover": 15,
            "dew_point_2m": 7.6,
            "visibility": 18000,
            "weather_code": 95,
            "is_day": 0
        },
        "daily": {
            "time": ["2026-12-03", "2026-12-04"],
            "sunrise": ["2026-12-03T07:05", "2026-12-04T07:06"],
            "sunset": ["2026-12-03T17:38", "2026-12-04T17:38"],
            "weather_code": [2, 61],
            "temperature_2m_min": [8.0, 9.5],
            "temperature_2m_max": [16.2, 14.1],
            "precipitation_probability_max": [10, 75],
            "uv_index_max": [4.2, 2.8],
            "cloud_cover_mean": [35, 85],
            "precipitation_sum": [0.0, 4.2]
        },
        "hourly": {
            "time": ["2026-12-03T19:00", "2026-12-03T21:00", "2026-12-03T22:00"],
            "temperature_2m": [14.0, 13.0, 12.2],
            "weather_code": [1, 2, 61],
            "precipitation_probability": [5, 10, 45],
            "is_day": [0, 0, 0],
            "cloud_cover": [10, 35, 80],
            "precipitation": [0.0, 0.0, 0.6]
        }
    }"#;

    #[test]
    fn parses_open_meteo_and_fixes_false_thunderstorm() {
        let cfg = AppConfig::default();
        let snap = parse_response(SAMPLE_OM, &cfg, 1796301000).expect("valid open-meteo");
        assert_eq!(snap.city, "北京");
        assert_eq!(snap.provider, ProviderKind::OpenMeteo);
        assert!(snap.current.is_night);
        assert_eq!(snap.current.condition_text, "晴");
        assert_eq!(snap.current.icon_name, "weather-clear-night-symbolic");
        assert_eq!(snap.current.wind_gusts_kmh, 18.5);
        assert_eq!(snap.current.dew_point_c, Some(7.6));
        assert_eq!(snap.current.visibility_km, Some(18.0));
        assert_eq!(snap.current.sunrise.as_deref(), Some("07:05"));
        assert_eq!(snap.current.sunset.as_deref(), Some("17:38"));
        assert_eq!(snap.hourly.len(), 2);
        assert_eq!(snap.daily[1].precip_prob_percent, 75);
    }

    #[test]
    fn parses_geocode_results() {
        let raw = r#"{"results":[{"name":"杭州","admin1":"浙江","country":"中国","latitude":30.2741,"longitude":120.1551,"timezone":"Asia/Shanghai"}]}"#;
        let list = parse_geocode_response(raw).expect("valid geo");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "杭州");
        assert_eq!(list[0].admin1, "浙江");
    }

    #[test]
    fn cape_fix_keeps_real_storm() {
        assert_eq!(fix_weather_code(95, 85.0, 5.0), 95);
        assert_eq!(fix_weather_code(95, 30.0, 0.0), 1);
        assert_eq!(fix_weather_code(95, 10.0, 0.0), 0);
    }

    #[test]
    fn parses_air_quality_and_current_hour_uv() {
        let aq =
            parse_air_quality_response(r#"{"current":{"us_aqi":60,"pm2_5":15.1,"pm10":16.5}}"#)
                .expect("valid aqi");
        assert_eq!(aq.aqi, 60);
        assert_eq!(aq.pm2_5, Some(15.1));
        assert_eq!(aq.pm10, Some(16.5));
        assert!(parse_air_quality_response(r#"{"current":{}}"#).is_none());

        let with_uv = SAMPLE_OM.replace(
            r#""precipitation": [0.0, 0.0, 0.6]"#,
            r#""precipitation": [0.0, 0.0, 0.6], "uv_index": [0.0, 0.5, 2.0]"#,
        );
        let cfg = AppConfig::default();
        let snap = parse_response(&with_uv, &cfg, 1796301000).expect("valid uv");
        // cur.time is 20:30, latest hourly <= 20:30 is 19:00 with uv_index 0.0
        assert_eq!(snap.current.uv_index, 0.0);
        assert_eq!(snap.current.uv_index_max, Some(4.2));
    }

    #[test]
    fn maps_full_official_wmo_4677_code_matrix() {
        let cases = [
            (0, "晴", WeatherIcon::Clear),
            (1, "晴间少云", WeatherIcon::Clear),
            (2, "多云", WeatherIcon::FewClouds),
            (3, "阴", WeatherIcon::Overcast),
            (45, "雾", WeatherIcon::Fog),
            (48, "雾", WeatherIcon::Fog),
            (51, "毛毛雨", WeatherIcon::ShowersScattered),
            (53, "毛毛雨", WeatherIcon::ShowersScattered),
            (55, "毛毛雨", WeatherIcon::ShowersScattered),
            (56, "冻雨", WeatherIcon::Showers),
            (57, "冻雨", WeatherIcon::Showers),
            (61, "小雨", WeatherIcon::ShowersScattered),
            (63, "中雨", WeatherIcon::Showers),
            (65, "大雨", WeatherIcon::Showers),
            (66, "冻雨", WeatherIcon::Showers),
            (67, "冻雨", WeatherIcon::Showers),
            (71, "雪", WeatherIcon::Snow),
            (73, "雪", WeatherIcon::Snow),
            (75, "雪", WeatherIcon::Snow),
            (77, "雪", WeatherIcon::Snow),
            (80, "小雨", WeatherIcon::ShowersScattered),
            (81, "中雨", WeatherIcon::Showers),
            (82, "大雨", WeatherIcon::Showers),
            (85, "雪", WeatherIcon::Snow),
            (86, "雪", WeatherIcon::Snow),
            (95, "雷阵雨", WeatherIcon::Storm),
            (96, "冰雹雷暴", WeatherIcon::Storm),
            (99, "冰雹雷暴", WeatherIcon::Storm),
            (120, "多云", WeatherIcon::FewClouds),
        ];
        for (code, want_text, want_icon) in cases {
            let (text, icon) = map_wmo_code(code);
            assert_eq!(text, want_text, "WMO code {code}");
            assert_eq!(icon, want_icon, "WMO code {code}");
        }
        // Issue #812 CAPE threshold exact boundaries
        assert_eq!(fix_weather_code(95, 19.9, 2.53), 0);
        assert_eq!(fix_weather_code(95, 20.0, 2.53), 1);
        assert_eq!(fix_weather_code(95, 39.9, 2.54), 95);
        assert_eq!(fix_weather_code(95, 40.0, 0.0), 95);
        assert_eq!(fix_weather_code(96, 5.0, 0.0), 96);
    }

    #[test]
    fn handles_open_meteo_null_arrays_and_extremes() {
        let null_and_extreme = r#"{
            "current": {
                "time": "2026-01-15T03:00",
                "temperature_2m": -42.5,
                "apparent_temperature": -51.0,
                "relative_humidity_2m": 105.0,
                "pressure_msl": 972.0,
                "wind_speed_10m": 118.4,
                "wind_gusts_10m": null,
                "wind_direction_10m": 365.0,
                "precipitation": 0.0,
                "cloud_cover": 102.0,
                "dew_point_2m": null,
                "visibility": 0.0,
                "weather_code": 77,
                "is_day": 0
            },
            "daily": {
                "time": ["2026-01-15", "2026-01-16"],
                "weather_code": [null, 99],
                "temperature_2m_min": [null, -30.0],
                "temperature_2m_max": [-25.0, null],
                "precipitation_probability_max": [null, 120]
            },
            "hourly": {
                "time": ["2026-01-15T03:00", "2026-01-15T04:00"],
                "temperature_2m": [-42.5, null],
                "weather_code": [null, 86],
                "precipitation_probability": [null, 200],
                "is_day": [null, 1]
            }
        }"#;
        let cfg = AppConfig::default();
        let snap = parse_response(null_and_extreme, &cfg, 1768446000)
            .expect("null arrays should parse cleanly");
        assert_eq!(snap.current.humidity_percent, 100);
        assert_eq!(snap.current.cloud_cover_percent, 100);
        assert_eq!(snap.current.wind_dir_deg, 360);
        assert_eq!(snap.current.wind_gusts_kmh, 118.4);
        assert_eq!(snap.current.visibility_km, Some(0.0));
        assert_eq!(snap.current.condition_text, "雪");
        assert_eq!(snap.hourly.len(), 2);
        assert_eq!(snap.hourly[0].condition_text, "雪");
        assert_eq!(snap.hourly[1].temp_c, -42.5);
        assert_eq!(snap.hourly[1].precip_prob_percent, 100);
        assert_eq!(snap.daily[0].temp_min_c, -42.5);
        assert_eq!(snap.daily[1].condition_text, "冰雹雷暴");
        assert_eq!(snap.daily[1].precip_prob_percent, 100);

        // Empty geocoding results (no "results" key in Open-Meteo response)
        assert!(parse_geocode_response(r#"{"generationtime_ms": 0.21}"#)
            .unwrap()
            .is_empty());

        // Polar null sunrise/sunset, null optional OmCurrent fields, and :30 cur_precip_prob alignment
        let polar_and_half_hour = r#"{
            "current": {
                "time": "2026-06-21T20:30",
                "temperature_2m": 4.0,
                "apparent_temperature": null,
                "relative_humidity_2m": null,
                "pressure_msl": null,
                "wind_speed_10m": null,
                "wind_direction_10m": null,
                "precipitation": null,
                "cloud_cover": null,
                "weather_code": null,
                "is_day": null
            },
            "daily": {
                "time": ["2026-06-21"],
                "weather_code": [0],
                "temperature_2m_min": [2.0],
                "temperature_2m_max": [7.0],
                "sunrise": [null],
                "sunset": [null]
            },
            "hourly": {
                "time": ["2026-06-21T20:00", "2026-06-21T21:00"],
                "temperature_2m": [4.0, 3.5],
                "weather_code": [0, 61],
                "precipitation_probability": [15, 85],
                "uv_index": [0.5, 0.1]
            }
        }"#;
        let polar =
            parse_response(polar_and_half_hour, &cfg, 1782073800).expect("polar nulls must parse");
        assert_eq!(polar.current.sunrise, None);
        assert_eq!(polar.current.sunset, None);
        assert_eq!(polar.current.feels_like_c, 4.0);
        assert_eq!(
            polar.current.precip_prob_percent,
            Some(15),
            "20:30 must align precip_prob with 20:00, not 21:00"
        );
        assert!((polar.current.uv_index - 0.5).abs() < 1e-6);
    }
}
