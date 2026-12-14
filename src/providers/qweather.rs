use crate::config::{atomic_write, default_qweather_quota_path, AppConfig};
use crate::model::{
    CurrentWeather, DailyPoint, HourlyPoint, ProviderKind, WeatherIcon, WeatherSnapshot,
};
use crate::providers::ProviderError;
use chrono::{FixedOffset, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// Number of QWeather API requests issued per weather refresh
/// (current + daily + hourly + weatheralert).
pub const QWEATHER_BATCH_COST: u32 = 4;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct QWeatherQuotaState {
    pub month: String,
    pub requests: u32,
    pub notified: bool,
}

impl QWeatherQuotaState {
    /// Natural calendar month in China Standard Time (UTC+8), matching QWeather's billing reset.
    pub fn current_month_cst(now_unix: i64) -> String {
        let cst = FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
        cst.timestamp_opt(now_unix, 0)
            .single()
            .map(|dt| dt.format("%Y-%m").to_string())
            .unwrap_or_else(|| Utc::now().format("%Y-%m").to_string())
    }

    pub fn load_for_month(path: &Path, month: &str) -> Self {
        let loaded = fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default();
        if loaded.month == month {
            loaded
        } else {
            Self {
                month: month.to_string(),
                requests: 0,
                notified: false,
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(path, format!("{body}\n").as_bytes())
    }

    pub fn can_spend(&self, cost: u32, limit: u32) -> bool {
        limit == 0 || self.requests.saturating_add(cost) <= limit
    }

    pub fn record_spend(&mut self, cost: u32) {
        self.requests = self.requests.saturating_add(cost);
    }
}

/// Read current month's QWeather quota usage for diagnostics/UI.
pub fn current_quota_snapshot() -> (String, u32) {
    let month = QWeatherQuotaState::current_month_cst(Utc::now().timestamp());
    let used = default_qweather_quota_path()
        .ok()
        .map(|p| QWeatherQuotaState::load_for_month(&p, &month).requests)
        .unwrap_or(0);
    (month, used)
}

/// Check hard monthly limit before allowing a QWeather fetch.
/// Returns `Ok(())` when within budget; returns `Err(used)` when hard cap is reached.
pub fn check_quota_allowance(limit: u32) -> Result<(), u32> {
    if limit == 0 {
        return Ok(());
    }
    let month = QWeatherQuotaState::current_month_cst(Utc::now().timestamp());
    let Ok(path) = default_qweather_quota_path() else {
        return Ok(());
    };
    let state = QWeatherQuotaState::load_for_month(&path, &month);
    if state.can_spend(QWEATHER_BATCH_COST, limit) {
        Ok(())
    } else {
        Err(state.requests)
    }
}

/// Record a QWeather API batch and persist atomically.
fn record_quota_usage(cost: u32) {
    let month = QWeatherQuotaState::current_month_cst(Utc::now().timestamp());
    if let Ok(path) = default_qweather_quota_path() {
        let mut state = QWeatherQuotaState::load_for_month(&path, &month);
        state.record_spend(cost);
        let _ = state.save(&path);
    }
}

/// Mark quota-exceeded notification as delivered for this month.
/// Returns `true` if this is the first time tripping this month (caller should notify).
pub fn claim_quota_notice_once() -> bool {
    let month = QWeatherQuotaState::current_month_cst(Utc::now().timestamp());
    let Ok(path) = default_qweather_quota_path() else {
        return false;
    };
    let mut state = QWeatherQuotaState::load_for_month(&path, &month);
    if state.notified {
        return false;
    }
    state.notified = true;
    let _ = state.save(&path);
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QwCurrentResp {
    obs_time: Option<String>,
    forecast_time: Option<String>,
    temperature: QwValue,
    feels_like: QwValue,
    dew_point: Option<QwValue>,
    humidity: Option<f64>,
    uv_index: Option<f64>,
    cloud_cover: Option<f64>,
    visibility: Option<QwValue>,
    pressure: Option<QwValue>,
    wind: Option<QwWind>,
    wind_gust: Option<QwValue>,
    precipitation: Option<QwPrecip>,
    condition: Option<QwCondition>,
}

#[derive(Debug, Deserialize)]
struct QwValue {
    value: f64,
}

#[derive(Debug, Deserialize)]
struct QwWind {
    speed: Option<QwValue>,
    direction: Option<QwDir>,
}

#[derive(Debug, Deserialize)]
struct QwDir {
    degree: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct QwPrecip {
    amount: Option<QwValue>,
    probability: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct QwCondition {
    code: Option<String>,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct QwDailyResp {
    days: Vec<QwDay>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QwDay {
    forecast_start_time: String,
    temperature_min: QwValue,
    temperature_max: QwValue,
    astro: Option<QwAstro>,
    daytime: QwDayPart,
}

#[derive(Debug, Deserialize)]
struct QwAstro {
    sunrise: Option<String>,
    sunset: Option<String>,
}

#[derive(Debug, Deserialize)]
struct QwDayPart {
    condition: Option<QwCondition>,
    precipitation: Option<QwPrecip>,
}

#[derive(Debug, Deserialize)]
struct QwHourlyResp {
    hours: Vec<QwHour>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QwHour {
    forecast_time: String,
    temperature: QwValue,
    condition: Option<QwCondition>,
    precipitation: Option<QwPrecip>,
}

#[derive(Debug, Deserialize)]
struct QwCodeProbe {
    code: Option<String>,
    error: Option<serde_json::Value>,
}

fn check_qweather_api_error(json_str: &str, label: &str) -> Result<(), String> {
    if let Ok(probe) = serde_json::from_str::<QwCodeProbe>(json_str) {
        if let Some(code) = probe.code.as_deref() {
            if code != "200" {
                return Err(format!("QWeather {label} error code {code}"));
            }
        }
        if let Some(err_obj) = probe.error {
            let status = err_obj
                .get("status")
                .and_then(|v| v.as_u64())
                .map(|v| v.to_string())
                .unwrap_or_else(|| "error".to_string());
            return Err(format!("QWeather {label} error {status}"));
        }
    }
    Ok(())
}

pub fn sanitize_host(raw: &str) -> Result<String, String> {
    let stripped = raw
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    if stripped.is_empty() {
        return Err("QWeather API host is not configured in config.json".to_string());
    }
    if stripped
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')))
    {
        return Err(format!("invalid QWeather API host: {stripped}"));
    }
    Ok(stripped.to_string())
}

pub fn fetch(agent: &ureq::Agent, cfg: &AppConfig) -> Result<WeatherSnapshot, ProviderError> {
    let key = cfg.qweather.api_key.trim();
    if key.is_empty() {
        return Err(ProviderError::Fatal(
            "QWeather API key is not configured in config.json".to_string(),
        ));
    }
    let host = sanitize_host(&cfg.qweather.host).map_err(ProviderError::Fatal)?;
    let lat = format!("{:.2}", cfg.latitude);
    let lon = format!("{:.2}", cfg.longitude);
    let lat_om = format!("{:.4}", cfg.latitude);
    let lon_om = format!("{:.4}", cfg.longitude);
    let tz = if cfg.timezone.trim().is_empty() {
        "auto"
    } else {
        cfg.timezone.trim()
    };

    let cur_url = format!("https://{host}/weather/v1/current/{lat}/{lon}");
    let daily_url = format!("https://{host}/weather/v1/daily/{lat}/{lon}");
    let hourly_url = format!("https://{host}/weather/v1/hourly/{lat}/{lon}");
    let alert_url = format!("https://{host}/weatheralert/v1/current/{lat}/{lon}");

    // Charge monthly quota right before issuing the 4 QWeather HTTP calls.
    record_quota_usage(QWEATHER_BATCH_COST);

    let (cur_res, daily_res, hourly_res, alert_res, aq_opt) = std::thread::scope(|s| {
        let h1 = s.spawn(|| get_json(agent, &cur_url, key, &[("localTime", "true")]));
        let h2 = s.spawn(|| {
            get_json(
                agent,
                &daily_url,
                key,
                &[("days", "7"), ("localTime", "true")],
            )
        });
        let h3 = s.spawn(|| {
            get_json(
                agent,
                &hourly_url,
                key,
                &[("hours", "28"), ("localTime", "true")],
            )
        });
        let h4 = s.spawn(|| get_json(agent, &alert_url, key, &[("localTime", "true")]));
        // Enrich PM2.5 & US AQI via free zero-key Open-Meteo Air Quality API (0 QWeather quota cost)
        let h5 = s.spawn(|| crate::providers::open_meteo::fetch_air_quality(&lat_om, &lon_om, tz));
        let r1 = h1.join().unwrap_or_else(|_| {
            Err(ProviderError::Fatal(
                "qweather current thread panicked".to_string(),
            ))
        });
        let r2 = h2.join().unwrap_or_else(|_| {
            Err(ProviderError::Fatal(
                "qweather daily thread panicked".to_string(),
            ))
        });
        let r3 = h3.join().unwrap_or_else(|_| {
            Err(ProviderError::Fatal(
                "qweather hourly thread panicked".to_string(),
            ))
        });
        let r4 = h4.join().ok().and_then(Result::ok);
        let r5 = h5.join().ok().flatten();
        (r1, r2, r3, r4, r5)
    });

    let cur_body = cur_res?;
    let daily_body = daily_res?;
    let hourly_body = hourly_res?;

    let mut snap = parse_responses(
        &cur_body,
        &daily_body,
        &hourly_body,
        cfg,
        Utc::now().timestamp(),
    )
    .map_err(ProviderError::Fatal)?;
    snap.current.air_quality = aq_opt;
    let warnings = alert_res
        .as_deref()
        .and_then(|body| crate::providers::warnings::parse_qweather_alerts_response(body).ok())
        .unwrap_or_else(|| crate::providers::warnings::fetch_regional_warnings(cfg));
    snap.official_warnings = warnings;
    Ok(snap)
}

fn get_json(
    agent: &ureq::Agent,
    url: &str,
    api_key: &str,
    params: &[(&str, &str)],
) -> Result<String, ProviderError> {
    let mut req = agent.get(url).set("X-QW-Api-Key", api_key);
    for (k, v) in params {
        req = req.query(k, v);
    }
    let resp = req.call()?;
    Ok(resp.into_string()?)
}

fn parse_qw_datetime(s: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(s)
        .or_else(|_| chrono::DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M%:z"))
        .ok()
}

fn is_timestamp_night(ts_str: &str, days: &[QwDay]) -> Option<bool> {
    let ts = parse_qw_datetime(ts_str)?;
    let day_prefix = ts_str.split('T').next().unwrap_or("");
    let matching_day = days
        .iter()
        .find(|d| d.forecast_start_time.starts_with(day_prefix))
        .or_else(|| days.first())?;
    let astro = matching_day.astro.as_ref()?;
    let sr = parse_qw_datetime(astro.sunrise.as_deref()?)?;
    let ss = parse_qw_datetime(astro.sunset.as_deref()?)?;
    // Guard against stale day astro (if sunrise/sunset are from a different local day than ts)
    if sr.date_naive() != ts.date_naive() {
        return None;
    }
    Some(ts < sr || ts > ss)
}

pub fn parse_responses(
    cur_json: &str,
    daily_json: &str,
    hourly_json: &str,
    cfg: &AppConfig,
    fetched_at_unix: i64,
) -> Result<WeatherSnapshot, String> {
    check_qweather_api_error(cur_json, "current")?;
    check_qweather_api_error(daily_json, "daily")?;
    check_qweather_api_error(hourly_json, "hourly")?;

    let cur: QwCurrentResp =
        serde_json::from_str(cur_json).map_err(|e| format!("QWeather current JSON error: {e}"))?;
    let daily_resp: QwDailyResp =
        serde_json::from_str(daily_json).map_err(|e| format!("QWeather daily JSON error: {e}"))?;
    let hourly_resp: QwHourlyResp = serde_json::from_str(hourly_json)
        .map_err(|e| format!("QWeather hourly JSON error: {e}"))?;

    let observed_at = cur
        .forecast_time
        .clone()
        .or_else(|| cur.obs_time.clone())
        .unwrap_or_default();

    let cur_code: u16 = cur
        .condition
        .as_ref()
        .and_then(|c| c.code.as_deref())
        .and_then(|s| s.parse().ok())
        .unwrap_or(999);
    let (default_text, cur_icon) = map_qweather_code(cur_code);
    let cur_text = cur
        .condition
        .as_ref()
        .and_then(|c| c.text.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_text);

    let is_night = is_night_code(cur_code)
        || is_timestamp_night(&observed_at, &daily_resp.days).unwrap_or(false);

    let hourly: Vec<HourlyPoint> = hourly_resp
        .hours
        .into_iter()
        .take(28)
        .map(|h| {
            let code: u16 = h
                .condition
                .as_ref()
                .and_then(|c| c.code.as_deref())
                .and_then(|s| s.parse().ok())
                .unwrap_or(999);
            let night = is_night_code(code)
                || is_timestamp_night(&h.forecast_time, &daily_resp.days).unwrap_or(false);
            let (fallback, icon) = map_qweather_code(code);
            let text = h
                .condition
                .as_ref()
                .and_then(|c| c.text.as_deref())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .to_string();
            let prob = h
                .precipitation
                .as_ref()
                .and_then(|p| p.probability)
                .map(|v| (v * 100.0).round().clamp(0.0, 100.0) as u8)
                .unwrap_or(0);
            let label = h
                .forecast_time
                .split('T')
                .nth(1)
                .map(|t| t.chars().take(5).collect::<String>())
                .unwrap_or_else(|| h.forecast_time.clone());
            HourlyPoint {
                time_iso: h.forecast_time,
                label,
                temp_c: h.temperature.value,
                precip_prob_percent: prob,
                is_night: night,
                condition_text: text,
                icon_name: icon.symbolic_name(night).to_string(),
            }
        })
        .collect();

    let extract_hhmm = |s: &str| {
        s.split('T')
            .nth(1)
            .map(|t| t.chars().take(5).collect::<String>())
            .filter(|v| !v.is_empty())
    };
    let sunrise = daily_resp
        .days
        .first()
        .and_then(|d| d.astro.as_ref())
        .and_then(|a| a.sunrise.as_deref())
        .and_then(extract_hhmm);
    let sunset = daily_resp
        .days
        .first()
        .and_then(|d| d.astro.as_ref())
        .and_then(|a| a.sunset.as_deref())
        .and_then(extract_hhmm);

    let daily: Vec<DailyPoint> = daily_resp
        .days
        .into_iter()
        .map(|d| {
            let code: u16 = d
                .daytime
                .condition
                .as_ref()
                .and_then(|c| c.code.as_deref())
                .and_then(|s| s.parse().ok())
                .unwrap_or(999);
            let (fallback, icon) = map_qweather_code(code);
            let text = d
                .daytime
                .condition
                .as_ref()
                .and_then(|c| c.text.as_deref())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .to_string();
            let prob = d
                .daytime
                .precipitation
                .as_ref()
                .and_then(|p| p.probability)
                .map(|v| (v * 100.0).round().clamp(0.0, 100.0) as u8)
                .unwrap_or(0);
            let date = d
                .forecast_start_time
                .split('T')
                .next()
                .unwrap_or(&d.forecast_start_time)
                .to_string();
            DailyPoint {
                date,
                temp_min_c: d.temperature_min.value,
                temp_max_c: d.temperature_max.value,
                precip_prob_percent: prob,
                condition_text: text,
                icon_name: icon.symbolic_name(false).to_string(),
            }
        })
        .collect();

    let wind_speed_kmh = cur
        .wind
        .as_ref()
        .and_then(|w| w.speed.as_ref())
        .map(|s| s.value * 3.6)
        .unwrap_or(0.0);
    let wind_gusts_kmh = cur
        .wind_gust
        .as_ref()
        .map(|g| g.value * 3.6)
        .unwrap_or(wind_speed_kmh);
    let wind_dir_deg = cur
        .wind
        .as_ref()
        .and_then(|w| w.direction.as_ref())
        .and_then(|d| d.degree)
        .unwrap_or(0.0)
        .round()
        .clamp(0.0, 360.0) as u16;

    Ok(WeatherSnapshot {
        schema_version: 2,
        fetched_at_unix,
        observed_at,
        provider: ProviderKind::Qweather,
        provider_label: ProviderKind::Qweather.display_name().to_string(),
        city: cfg.city.clone(),
        city_zh: cfg.city_zh.clone(),
        city_en: cfg.city_en.clone(),
        latitude: cfg.latitude,
        longitude: cfg.longitude,
        current: CurrentWeather {
            temp_c: cur.temperature.value,
            feels_like_c: cur.feels_like.value,
            humidity_percent: (cur.humidity.unwrap_or(0.0) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
            wind_speed_kmh,
            wind_gusts_kmh,
            wind_dir_deg,
            pressure_hpa: cur.pressure.as_ref().map(|p| p.value).unwrap_or(0.0),
            precipitation_mm: cur
                .precipitation
                .as_ref()
                .and_then(|p| p.amount.as_ref())
                .map(|a| a.value)
                .unwrap_or(0.0),
            precip_prob_percent: hourly.first().map(|h| h.precip_prob_percent),
            cloud_cover_percent: (cur.cloud_cover.unwrap_or(0.0) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
            uv_index: cur.uv_index.unwrap_or(0.0),
            dew_point_c: cur.dew_point.as_ref().map(|d| d.value),
            visibility_km: cur.visibility.as_ref().map(|v| (v.value / 1000.0).max(0.0)),
            sunrise,
            sunset,
            is_night,
            condition_text: cur_text.to_string(),
            icon_name: cur_icon.symbolic_name(is_night).to_string(),
            weather_code: None,
            uv_index_max: None,
            air_quality: None,
        },
        hourly,
        daily,
        saved_locations: Vec::new(),
        active_location_index: None,
        official_warnings: Vec::new(),
    })
}

fn is_night_code(code: u16) -> bool {
    matches!(code, 150..=153 | 350 | 351 | 456 | 457)
}

pub fn map_qweather_code(code: u16) -> (&'static str, WeatherIcon) {
    match code {
        100 | 150 => ("晴", WeatherIcon::Clear),
        101..=103 | 151..=153 => ("多云", WeatherIcon::FewClouds),
        104 => ("阴", WeatherIcon::Overcast),
        300 | 305 | 309 | 314 | 350 => ("阵雨", WeatherIcon::ShowersScattered),
        302..=304 | 321..=322 => ("雷阵雨", WeatherIcon::Storm),
        301 | 306..=308 | 310..=313 | 315..=320 | 323..=327 | 351 | 399 => {
            ("雨", WeatherIcon::Showers)
        }
        400..=410 | 456..=457 | 499 => ("雪", WeatherIcon::Snow),
        500..=515 => ("雾霾", WeatherIcon::Fog),
        _ => ("多云", WeatherIcon::FewClouds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_key_and_host() {
        let cfg = AppConfig {
            provider: ProviderKind::Qweather,
            ..Default::default()
        };
        let agent = ureq::Agent::new();
        let err = fetch(&agent, &cfg).unwrap_err();
        assert!(err.to_string().contains("API key"));
        // A missing key is a config problem: retrying cannot help.
        assert!(matches!(err, ProviderError::Fatal(_)), "got: {err:?}");
        assert!(sanitize_host("bad.host/v7").is_err());
        assert!(sanitize_host("user@bad.host").is_err());
        assert_eq!(
            sanitize_host("https://api.qweatherapi.com/").unwrap(),
            "api.qweatherapi.com"
        );
    }

    #[test]
    fn parses_qweather_payload() {
        let cur = r#"{
            "obsTime": "2026-12-03T20:00+08:00",
            "temperature": {"value": 14.2},
            "feelsLike": {"value": 12.6},
            "humidity": 0.62,
            "uvIndex": 1.0,
            "cloudCover": 0.3,
            "pressure": {"value": 1020.0},
            "wind": {"speed": {"value": 2.5}, "direction": {"degree": 180}},
            "precipitation": {"amount": {"value": 0.0}},
            "condition": {"code": "150", "text": "晴"}
        }"#;
        let daily = r#"{
            "days": [{
                "forecastStartTime": "2026-12-03T00:00+08:00",
                "temperatureMin": {"value": 8.0},
                "temperatureMax": {"value": 16.0},
                "astro": {"sunrise": "2026-12-03T07:05+08:00", "sunset": "2026-12-03T17:38+08:00"},
                "daytime": {"condition": {"code": "101", "text": "多云"}, "precipitation": {"probability": 0.1}}
            }]
        }"#;
        let hourly = r#"{
            "hours": [{
                "forecastTime": "2026-12-03T21:00+08:00",
                "temperature": {"value": 13.0},
                "condition": {"code": "302", "text": "雷阵雨"},
                "precipitation": {"probability": 0.65}
            }]
        }"#;
        let cfg = AppConfig::default();
        let snap = parse_responses(cur, daily, hourly, &cfg, 1796301000).expect("valid qw");
        assert_eq!(snap.provider, ProviderKind::Qweather);
        assert!(snap.current.is_night);
        assert_eq!(snap.current.icon_name, "weather-clear-night-symbolic");
        assert_eq!(snap.current.humidity_percent, 62);
        assert_eq!(snap.hourly[0].precip_prob_percent, 65);
        assert_eq!(snap.hourly[0].icon_name, "weather-storm-symbolic");
    }

    #[test]
    fn maps_qweather_codes_and_rejects_non_200_errors() {
        let matrix = [
            (100, "晴", WeatherIcon::Clear, false),
            (150, "晴", WeatherIcon::Clear, true),
            (101, "多云", WeatherIcon::FewClouds, false),
            (151, "多云", WeatherIcon::FewClouds, true),
            (104, "阴", WeatherIcon::Overcast, false),
            (300, "阵雨", WeatherIcon::ShowersScattered, false),
            (302, "雷阵雨", WeatherIcon::Storm, false),
            (305, "阵雨", WeatherIcon::ShowersScattered, false),
            (306, "雨", WeatherIcon::Showers, false),
            (350, "阵雨", WeatherIcon::ShowersScattered, true),
            (400, "雪", WeatherIcon::Snow, false),
            (456, "雪", WeatherIcon::Snow, true),
            (500, "雾霾", WeatherIcon::Fog, false),
            (511, "雾霾", WeatherIcon::Fog, false),
            (999, "多云", WeatherIcon::FewClouds, false),
        ];
        for (code, want_text, want_icon, want_night) in matrix {
            let (text, icon) = map_qweather_code(code);
            assert_eq!(text, want_text, "QWeather {code}");
            assert_eq!(icon, want_icon, "QWeather {code}");
            assert_eq!(is_night_code(code), want_night, "night {code}");
        }

        // Real QWeather non-200 error payloads omit weather fields (e.g. {"code":"401"})
        let ok_daily = r#"{"days":[]}"#;
        let ok_hourly = r#"{"hours":[]}"#;
        let err_401 = r#"{"code":"401"}"#;
        let err_404 = r#"{"code":"404"}"#;
        let err_rfc7807 = r#"{"error":{"status":403,"title":"Forbidden"}}"#;
        let cfg = AppConfig::default();
        assert!(parse_responses(err_401, ok_daily, ok_hourly, &cfg, 0)
            .unwrap_err()
            .contains("401"));
        assert!(parse_responses(err_404, ok_daily, ok_hourly, &cfg, 0)
            .unwrap_err()
            .contains("404"));
        assert!(parse_responses(err_rfc7807, ok_daily, ok_hourly, &cfg, 0)
            .unwrap_err()
            .contains("403"));
        assert!(sanitize_host("bad\\host").is_err());
        assert!(sanitize_host("bad\nhost").is_err());

        // Minimal QWeather payload missing optional gusts/visibility/astro/pressure
        let min_cur = r#"{"obsTime":"2026-06-06T08:10+08:00","temperature":{"value":18.0},"feelsLike":{"value":17.0},"condition":{"code":"305","text":""}}"#;
        let snap = parse_responses(min_cur, ok_daily, ok_hourly, &cfg, 1000).expect("minimal qw");
        assert_eq!(snap.current.condition_text, "阵雨");
        assert_eq!(snap.current.wind_gusts_kmh, 0.0);
        assert_eq!(snap.current.visibility_km, None);
        assert_eq!(snap.current.sunrise, None);

        // Midnight rollover (current day ahead of stale days[0] must NOT flip daytime to night)
        // AND hourly rain code 305 at 02:00 AM must become is_night = true via day's astro sunrise/sunset.
        let rollover_cur = r#"{"obsTime":"2026-12-04T09:00+08:00","temperature":{"value":14.0},"feelsLike":{"value":13.0},"condition":{"code":"100","text":"晴"}}"#;
        let rollover_daily = r#"{"days":[
            {"forecastStartTime":"2026-12-03T00:00+08:00","temperatureMin":{"value":8.0},"temperatureMax":{"value":15.0},"astro":{"sunrise":"2026-12-03T07:05+08:00","sunset":"2026-12-03T17:38+08:00"},"daytime":{"condition":{"code":"100","text":"晴"}}},
            {"forecastStartTime":"2026-12-04T00:00+08:00","temperatureMin":{"value":9.0},"temperatureMax":{"value":16.0},"astro":{"sunrise":"2026-12-04T07:06+08:00","sunset":"2026-12-04T17:38+08:00"},"daytime":{"condition":{"code":"100","text":"晴"}}}
        ]}"#;
        let night_rain_hourly = r#"{"hours":[
            {"forecastTime":"2026-12-04T02:00+08:00","temperature":{"value":10.0},"condition":{"code":"305","text":"小雨"}},
            {"forecastTime":"2026-12-04T12:00+08:00","temperature":{"value":15.0},"condition":{"code":"305","text":"小雨"}},
            {"forecastTime":"2026-12-04T21:00:00+08:00","temperature":{"value":11.0},"condition":{"code":"104","text":"阴"}}
        ]}"#;
        let r_snap =
            parse_responses(rollover_cur, rollover_daily, night_rain_hourly, &cfg, 2000).unwrap();
        assert!(
            !r_snap.current.is_night,
            "09:00 AM on Dec 4 must be daytime"
        );
        assert!(
            r_snap.hourly[0].is_night,
            "02:00 AM rain without night icon code must be marked night via astro"
        );
        assert!(!r_snap.hourly[1].is_night, "12:00 PM rain must be daytime");
        assert!(
            r_snap.hourly[2].is_night,
            "21:00 overcast (with seconds) must be night"
        );
    }

    #[test]
    fn quota_state_enforces_hard_limit_and_resets_monthly() {
        let mut st = QWeatherQuotaState {
            month: "2026-12".into(),
            requests: 39_996,
            notified: false,
        };
        assert!(st.can_spend(QWEATHER_BATCH_COST, 40_000));
        st.record_spend(QWEATHER_BATCH_COST);
        assert_eq!(st.requests, 40_000);
        assert!(!st.can_spend(QWEATHER_BATCH_COST, 40_000));
        // Limit 0 disables cap explicitly
        assert!(st.can_spend(QWEATHER_BATCH_COST, 0));

        // Saving and loading under a new month resets requests and notified flag
        let tmp = std::env::temp_dir().join(format!("sw-quota-test-{}.json", std::process::id()));
        st.notified = true;
        st.save(&tmp).expect("save quota state");
        let same = QWeatherQuotaState::load_for_month(&tmp, "2026-12");
        assert_eq!(same.requests, 40_000);
        assert!(same.notified);
        let next = QWeatherQuotaState::load_for_month(&tmp, "2027-01");
        assert_eq!(next.month, "2027-01");
        assert_eq!(next.requests, 0);
        assert!(!next.notified);
        let _ = fs::remove_file(&tmp);
    }
}
