use crate::config::{atomic_write, AlertConfig};
use crate::model::WeatherSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WeatherAlert {
    pub category: String,
    pub icon: String,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub critical: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertState {
    pub last_sent: HashMap<String, i64>,
}

impl AlertState {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(path, format!("{body}\n").as_bytes())
    }

    pub fn is_cooled_down(&self, key: &str, now_unix: i64, cooldown_secs: i64) -> bool {
        match self.last_sent.get(key) {
            Some(&prev) => now_unix.saturating_sub(prev) >= cooldown_secs,
            None => true,
        }
    }

    pub fn record_sent(&mut self, key: String, now_unix: i64) {
        // Keep state compact: prune entries older than 7 days
        self.last_sent
            .retain(|_, &mut ts| now_unix.saturating_sub(ts) <= 7 * 86_400);
        self.last_sent.insert(key, now_unix);
    }
}

pub fn detect_system_lang() -> &'static str {
    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let low = val.trim().to_ascii_lowercase();
            if low.is_empty() || low == "c" || low == "posix" {
                continue;
            }
            if low.starts_with("zh") {
                return "zh";
            }
            if low.starts_with("en") {
                return "en";
            }
        }
    }
    "zh"
}

fn display_city(snap: &WeatherSnapshot, lang: &str) -> String {
    if lang == "en" {
        if let Some(en) = snap
            .city_en
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return en.to_string();
        }
    } else if let Some(zh) = snap
        .city_zh
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return zh.to_string();
    }
    snap.city.clone()
}

fn is_severe_wmo(code: u16) -> bool {
    matches!(code, 56 | 57 | 66 | 67 | 95 | 96 | 99)
}

/// Evaluate high-signal, non-spammy weather shift alerts from a snapshot.
/// Returns at most one primary alert per category in priority order.
pub fn evaluate_alerts(snap: &WeatherSnapshot, cfg: &AlertConfig, lang: &str) -> Vec<WeatherAlert> {
    if !cfg.enabled {
        return Vec::new();
    }
    let is_en = lang == "en";
    let city = display_city(snap, lang);
    let cur = &snap.current;
    let mut alerts = Vec::new();

    // 0. Official regional / national meteorological warnings (highest priority)
    for warn in &snap.official_warnings {
        let is_critical = matches!(warn.level_color.as_str(), "red" | "orange");
        let icon = if is_critical {
            "weather-storm-symbolic"
        } else {
            "dialog-warning-symbolic"
        };
        let title = if warn.headline.contains(&city) {
            warn.headline.clone()
        } else {
            format!("{city} · {}", warn.headline)
        };
        let body = warn
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let origin = warn.sender.as_deref().unwrap_or(&warn.source);
                match warn.issued_at.as_deref() {
                    Some(ts) => format!("{origin} · {ts}"),
                    None => origin.to_string(),
                }
            });
        alerts.push(WeatherAlert {
            category: "official".to_string(),
            icon: icon.to_string(),
            title,
            body,
            dedup_key: Some(format!("official|{}|{}", snap.city, warn.id)),
            critical: is_critical,
        });
    }

    // 1. Severe weather (thunderstorm, hail, freezing rain)
    if let Some(code) = cur.weather_code {
        if is_severe_wmo(code) {
            let (title, body) = if is_en {
                (
                    format!("{city} · Severe Weather"),
                    format!(
                        "{} ({:.0}°C). Take precautions outdoors.",
                        cur.condition_text, cur.temp_c
                    ),
                )
            } else {
                (
                    format!("{city} · 强对流/恶劣天气提醒"),
                    format!(
                        "当前 {}（{:.0}°C），外出请注意安全防护。",
                        cur.condition_text, cur.temp_c
                    ),
                )
            };
            alerts.push(WeatherAlert {
                category: "severe".to_string(),
                icon: "weather-storm-symbolic".to_string(),
                title,
                body,
                dedup_key: None,
                critical: true,
            });
        }
    }

    // 2. Upcoming rain transition (not yet raining now, but high rain probability in next 1..=3h)
    if cur.precipitation_mm < 0.1 {
        let upcoming_rain = snap
            .hourly
            .iter()
            .skip(1)
            .take(3)
            .find(|h| h.precip_prob_percent >= cfg.rain_prob_threshold);
        if let Some(slot) = upcoming_rain {
            let (title, body) = if is_en {
                (
                    format!("{city} · Rain Expected"),
                    format!(
                        "Rain likely around {} ({}% chance). Bring an umbrella.",
                        slot.label, slot.precip_prob_percent
                    ),
                )
            } else {
                (
                    format!("{city} · 即将降雨提醒"),
                    format!(
                        "预计 {} 附近可能降雨（降水概率 {}%），出门记得带伞。",
                        slot.label, slot.precip_prob_percent
                    ),
                )
            };
            alerts.push(WeatherAlert {
                category: "rain".to_string(),
                icon: "weather-showers-symbolic".to_string(),
                title,
                body,
                dedup_key: None,
                critical: false,
            });
        }
    }

    // 3. Strong wind gusts
    if cur.wind_gusts_kmh.is_finite() && cur.wind_gusts_kmh >= cfg.gust_kmh_threshold {
        let (title, body) = if is_en {
            (
                format!("{city} · Strong Wind Gusts"),
                format!(
                    "Gusts up to {:.0} km/h. Secure loose items outdoors.",
                    cur.wind_gusts_kmh
                ),
            )
        } else {
            (
                format!("{city} · 大风阵风提醒"),
                format!(
                    "当前阵风达 {:.0} km/h，外出请注意防风。",
                    cur.wind_gusts_kmh
                ),
            )
        };
        alerts.push(WeatherAlert {
            category: "wind".to_string(),
            icon: "weather-windy-symbolic".to_string(),
            title,
            body,
            dedup_key: None,
            critical: false,
        });
    }

    // 4. Unhealthy air quality
    if let Some(aq) = &cur.air_quality {
        if aq.aqi >= cfg.aqi_threshold {
            let (title, body) = if is_en {
                (
                    format!("{city} · Poor Air Quality"),
                    format!("AQI {} — limit prolonged outdoor exertion.", aq.aqi),
                )
            } else {
                (
                    format!("{city} · 空气质量预警"),
                    format!("当前 AQI {}，建议减少长时间户外活动并做好防护。", aq.aqi),
                )
            };
            alerts.push(WeatherAlert {
                category: "air".to_string(),
                icon: "weather-fog-symbolic".to_string(),
                title,
                body,
                dedup_key: None,
                critical: false,
            });
        }
    }

    // 5. Sharp temperature drop over the next 6 hours
    if cur.temp_c.is_finite() && cfg.temp_drop_c_threshold > 0.0 {
        if let Some(min_next) = snap
            .hourly
            .iter()
            .skip(1)
            .take(6)
            .map(|h| h.temp_c)
            .filter(|t| t.is_finite())
            .reduce(f64::min)
        {
            let drop = cur.temp_c - min_next;
            if drop >= cfg.temp_drop_c_threshold {
                let (title, body) = if is_en {
                    (
                        format!("{city} · Sharp Temperature Drop"),
                        format!(
                            "Temperature dropping {:.0}°C ({:.0}° → {:.0}°) over the next 6 hours.",
                            drop, cur.temp_c, min_next
                        ),
                    )
                } else {
                    (
                        format!("{city} · 剧烈降温提醒"),
                        format!(
                            "未来 6 小时气温将下降 {:.0}°C（{:.0}° → {:.0}°），请注意添衣保暖。",
                            drop, cur.temp_c, min_next
                        ),
                    )
                };
                alerts.push(WeatherAlert {
                    category: "temp_drop".to_string(),
                    icon: "weather-snow-symbolic".to_string(),
                    title,
                    body,
                    dedup_key: None,
                    critical: false,
                });
            }
        }
    }

    alerts
}

/// Return whether desktop notification dispatch is available in the current session.
pub fn can_dispatch_desktop_notifications() -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        std::env::var_os("CI").is_none()
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        false
    }
}

/// Filter alerts through per-(city, category) cooldown and dispatch via OS notifications.
/// Returns the alerts that were actually dispatched.
pub fn dispatch_due_alerts(
    snap: &WeatherSnapshot,
    cfg: &AlertConfig,
    state_path: &Path,
    now_unix: i64,
    lang: &str,
) -> Vec<WeatherAlert> {
    let candidates = evaluate_alerts(snap, cfg, lang);
    if candidates.is_empty() {
        return Vec::new();
    }
    // Skip desktop notification dispatch in headless / CI environments
    if !can_dispatch_desktop_notifications() {
        return Vec::new();
    }

    let mut state = AlertState::load(state_path);
    let cooldown_secs = (cfg.cooldown_minutes.clamp(15, 1440) as i64) * 60;
    let mut sent = Vec::new();

    for alert in candidates {
        let (key, effective_cooldown) = match &alert.dedup_key {
            Some(k) => (k.clone(), cooldown_secs.max(86_400)),
            None => (format!("{}|{}", snap.city, alert.category), cooldown_secs),
        };
        if !state.is_cooled_down(&key, now_unix, effective_cooldown) {
            continue;
        }
        if send_desktop_notification(&alert, lang).is_ok() {
            state.record_sent(key, now_unix);
            sent.push(alert);
        }
    }

    if !sent.is_empty() {
        let _ = state.save(state_path);
    }
    sent
}

pub fn app_name_for_lang(lang: &str) -> &'static str {
    if lang == "en" {
        "SimpleWeather RS"
    } else {
        "简约天气"
    }
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn gvariant_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn send_desktop_notification(alert: &WeatherAlert, lang: &str) -> Result<(), String> {
    let app_name = app_name_for_lang(lang);
    let urgency = if alert.critical { "critical" } else { "normal" };

    // 1. Prefer routing through the live GNOME Shell extension D-Bus bridge so
    //    clicking the notification banner opens the weather popover directly.
    if let Ok(out) = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "io.github.simpleweatherrs.Extension",
            "--object-path",
            "/io/github/simpleweatherrs/Extension",
            "--method",
            "io.github.simpleweatherrs.Extension.Notify",
            &gvariant_quote(app_name),
            &gvariant_quote(&alert.title),
            &gvariant_quote(&alert.body),
            &gvariant_quote(&alert.icon),
            if alert.critical { "true" } else { "false" },
        ])
        .output()
    {
        if out.status.success() {
            return Ok(());
        }
    }

    // 2. Fallback for headless / non-GNOME desktops: standard `notify-send`
    //    with resident hint so clicked/timed-out banners stay inspectable in tray.
    if let Ok(out) = Command::new("notify-send")
        .args([
            &format!("--app-name={app_name}"),
            &format!("--urgency={urgency}"),
            "--hint=boolean:resident:true",
            "--icon",
            &alert.icon,
            &alert.title,
            &alert.body,
        ])
        .output()
    {
        if out.status.success() {
            return Ok(());
        }
    }

    let hints = if alert.critical {
        "{'urgency': <byte 2>, 'resident': <true>}"
    } else {
        "{'resident': <true>}"
    };
    let out = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
            &gvariant_quote(app_name),
            "0",
            &gvariant_quote(&alert.icon),
            &gvariant_quote(&alert.title),
            &gvariant_quote(&alert.body),
            "[]",
            hints,
            "7000",
        ])
        .output()
        .map_err(|e| format!("notification dispatch failed: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(target_os = "macos")]
pub fn send_desktop_notification(alert: &WeatherAlert, lang: &str) -> Result<(), String> {
    let app_name = app_name_for_lang(lang);
    let out = Command::new("osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv)",
            "-e",
            "end run",
            "--",
            &alert.body,
            app_name,
            &alert.title,
        ])
        .output()
        .map_err(|e| format!("macOS notification dispatch failed: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(target_os = "windows")]
pub fn send_desktop_notification(alert: &WeatherAlert, lang: &str) -> Result<(), String> {
    let app_name = app_name_for_lang(lang);
    let script = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast><visual><binding template="ToastText02"><text id="1"></text><text id="2"></text></binding></visual></toast>')
$nodes = $xml.GetElementsByTagName('text')
$nodes.Item(0).AppendChild($xml.CreateTextNode($env:SW_TITLE)) | Out-Null
$nodes.Item(1).AppendChild($xml.CreateTextNode($env:SW_BODY)) | Out-Null
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($env:SW_APP).Show($toast)
"#;
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("SW_APP", app_name)
        .env("SW_TITLE", &alert.title)
        .env("SW_BODY", &alert.body)
        .output()
        .map_err(|e| format!("Windows notification dispatch failed: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
pub fn send_desktop_notification(_alert: &WeatherAlert, _lang: &str) -> Result<(), String> {
    Err("desktop notifications are unsupported on this platform".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AirQuality, CurrentWeather, HourlyPoint, ProviderKind};

    fn sample_snap() -> WeatherSnapshot {
        WeatherSnapshot {
            schema_version: 2,
            fetched_at_unix: 1_700_000_000,
            observed_at: "2026-12-06T14:00".into(),
            provider: ProviderKind::OpenMeteo,
            provider_label: "Open-Meteo".into(),
            city: "杭州".into(),
            city_zh: Some("杭州".into()),
            city_en: Some("Hangzhou".into()),
            latitude: 30.2741,
            longitude: 120.1551,
            current: CurrentWeather {
                temp_c: 22.0,
                feels_like_c: 22.0,
                humidity_percent: 60,
                wind_speed_kmh: 10.0,
                wind_gusts_kmh: 15.0,
                wind_dir_deg: 90,
                pressure_hpa: 1013.0,
                precipitation_mm: 0.0,
                precip_prob_percent: Some(10),
                cloud_cover_percent: 30,
                uv_index: 2.0,
                dew_point_c: Some(12.0),
                visibility_km: Some(15.0),
                sunrise: Some("07:00".into()),
                sunset: Some("17:30".into()),
                is_night: false,
                condition_text: "多云".into(),
                icon_name: "weather-few-clouds-symbolic".into(),
                weather_code: Some(2),
                uv_index_max: Some(4.0),
                air_quality: Some(AirQuality {
                    aqi: 45,
                    pm2_5: Some(12.0),
                    pm10: Some(20.0),
                }),
            },
            hourly: vec![
                HourlyPoint {
                    time_iso: "2026-12-06T14:00".into(),
                    label: "14:00".into(),
                    temp_c: 22.0,
                    precip_prob_percent: 10,
                    is_night: false,
                    condition_text: "多云".into(),
                    icon_name: "weather-few-clouds-symbolic".into(),
                },
                HourlyPoint {
                    time_iso: "2026-12-06T15:00".into(),
                    label: "15:00".into(),
                    temp_c: 21.0,
                    precip_prob_percent: 20,
                    is_night: false,
                    condition_text: "多云".into(),
                    icon_name: "weather-few-clouds-symbolic".into(),
                },
                HourlyPoint {
                    time_iso: "2026-12-06T16:00".into(),
                    label: "16:00".into(),
                    temp_c: 20.0,
                    precip_prob_percent: 25,
                    is_night: false,
                    condition_text: "多云".into(),
                    icon_name: "weather-few-clouds-symbolic".into(),
                },
            ],
            daily: vec![],
            saved_locations: vec![],
            active_location_index: None,
            official_warnings: vec![],
        }
    }

    #[test]
    fn calm_weather_produces_zero_alerts() {
        let snap = sample_snap();
        let cfg = AlertConfig::default();
        assert!(evaluate_alerts(&snap, &cfg, "zh").is_empty());
        assert!(evaluate_alerts(&snap, &cfg, "en").is_empty());
    }

    #[test]
    fn upcoming_rain_gusts_aqi_temp_drop_and_severe_all_trigger() {
        let mut snap = sample_snap();
        snap.current.weather_code = Some(95);
        snap.current.wind_gusts_kmh = 52.0;
        snap.current.air_quality = Some(AirQuality {
            aqi: 175,
            pm2_5: Some(88.0),
            pm10: None,
        });
        snap.hourly[2].precip_prob_percent = 85;
        snap.hourly[2].temp_c = 12.0; // 10C drop from 22C

        let cfg = AlertConfig::default();
        let alerts_zh = evaluate_alerts(&snap, &cfg, "zh");
        let cats: Vec<&str> = alerts_zh.iter().map(|a| a.category.as_str()).collect();
        assert_eq!(cats, vec!["severe", "rain", "wind", "air", "temp_drop"]);

        let alerts_en = evaluate_alerts(&snap, &cfg, "en");
        assert!(alerts_en[0].title.contains("Hangzhou"));
        assert!(alerts_en[1].body.contains("16:00"));
        assert!(alerts_en[1].body.contains("85%"));

        // Disabled alert config suppresses everything
        let mut off = cfg.clone();
        off.enabled = false;
        assert!(evaluate_alerts(&snap, &off, "zh").is_empty());
    }

    #[test]
    fn already_raining_suppresses_upcoming_rain_duplicate() {
        let mut snap = sample_snap();
        snap.current.precipitation_mm = 1.5;
        snap.hourly[1].precip_prob_percent = 90;
        let alerts = evaluate_alerts(&snap, &AlertConfig::default(), "zh");
        assert!(!alerts.iter().any(|a| a.category == "rain"));
    }

    #[test]
    fn cooldown_state_blocks_repeats_and_prunes_old_entries() {
        let mut st = AlertState::default();
        assert!(st.is_cooled_down("杭州|rain", 10_000, 3600));
        st.record_sent("杭州|rain".into(), 10_000);
        assert!(!st.is_cooled_down("杭州|rain", 12_000, 3600));
        assert!(st.is_cooled_down("杭州|rain", 13_600, 3600));

        // Recording a much newer alert prunes entries >7 days old
        st.record_sent("北京|wind".into(), 10_000 + 8 * 86_400);
        assert!(!st.last_sent.contains_key("杭州|rain"));
        assert!(st.last_sent.contains_key("北京|wind"));
    }

    #[test]
    fn official_warnings_emit_before_local_rules_and_mark_critical() {
        use crate::model::OfficialWarning;
        let mut snap = sample_snap();
        snap.official_warnings.push(OfficialWarning {
            id: "330100_20261207_orange".into(),
            headline: "浙江省杭州市气象台发布大风橙色预警信号".into(),
            event: "大风橙色预警信号".into(),
            severity: "severe".into(),
            level_color: "orange".into(),
            sender: Some("浙江省杭州市气象台".into()),
            issued_at: Some("2026/12/07 11:30".into()),
            expires_at: None,
            description: Some("预计未来12小时将出现9级以上大风。".into()),
            source: "NMC China".into(),
        });

        let alerts = evaluate_alerts(&snap, &AlertConfig::default(), "zh");
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].category, "official");
        assert!(alerts[0].critical);
        assert_eq!(
            alerts[0].dedup_key.as_deref(),
            Some("official|杭州|330100_20261207_orange")
        );
        assert!(alerts[0].body.contains("9级以上大风"));
    }

    #[test]
    fn gvariant_quote_escapes_special_chars() {
        assert_eq!(
            gvariant_quote("It's 10°\nLine2\\end"),
            "'It\\'s 10°\\nLine2\\\\end'"
        );
    }
}
