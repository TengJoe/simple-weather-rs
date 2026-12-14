mod alerts;
mod config;
mod model;
mod providers;

use chrono::Utc;
use config::{
    atomic_write, default_alert_state_path, default_cache_path, default_config_path,
    load_or_init_config, save_config, AppConfig,
};
use model::{ProviderKind, SavedLocationBrief, WeatherSnapshot};
use std::fs;
use std::path::Path;
use std::process;

fn main() {
    if let Err(err) = run() {
        eprintln!("weatherctl: {err}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return Ok(());
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("weatherctl {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let cfg_path = default_config_path()?;
    let cache_path = default_cache_path()?;

    match args[0].as_str() {
        "fetch" => {
            let mut force = false;
            let mut locate = false;
            let mut json_out = false;
            let mut no_notify = false;
            let mut lang: Option<&'static str> = None;
            let mut max_age_secs: Option<i64> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--force" => force = true,
                    "--locate" => locate = true,
                    "--json" => json_out = true,
                    "--no-notify" => no_notify = true,
                    "--lang" => {
                        i += 1;
                        let val = args.get(i).ok_or("--lang requires zh or en")?;
                        lang = Some(parse_lang(val)?);
                    }
                    "--max-age-secs" => {
                        i += 1;
                        let val = args
                            .get(i)
                            .ok_or("--max-age-secs requires an integer argument")?;
                        let secs = val
                            .parse::<i64>()
                            .map_err(|_| format!("invalid --max-age-secs value: {val}"))?;
                        if secs < 0 {
                            return Err(format!("--max-age-secs must be >= 0: {val}"));
                        }
                        max_age_secs = Some(secs);
                    }
                    other => return Err(format!("unknown flag for fetch: {other}")),
                }
                i += 1;
            }
            let eff_lang = lang.unwrap_or_else(alerts::detect_system_lang);

            let mut cfg = load_or_init_config(&cfg_path)?;
            let ttl = max_age_secs
                .unwrap_or_else(|| cfg.refresh_minutes.clamp(5, 180).saturating_mul(60) as i64);

            if !force && !locate {
                if let Some(cached) = read_fresh_cache(&cache_path, &cfg, ttl) {
                    if json_out {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&cached).map_err(|e| e.to_string())?
                        );
                    } else {
                        println!(
                            "cached: {} {:.1}°C {} ({})",
                            cached.city,
                            cached.current.temp_c,
                            cached.current.condition_text,
                            cached.provider_label
                        );
                    }
                    return Ok(());
                }
            }

            if locate {
                match providers::auto_locate(eff_lang) {
                    Ok(loc) => {
                        apply_location_to_config(&mut cfg, &loc);
                        if let Err(e) = save_config(&cfg_path, &cfg) {
                            eprintln!("warning: failed to save located config: {e}");
                        }
                    }
                    Err(e) => {
                        eprintln!("warning: auto-locate skipped: {e}");
                    }
                }
            }

            let mut snapshot = providers::fetch_weather(&cfg)?;
            attach_saved_locations(&mut snapshot, &cfg);
            let pretty = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
            atomic_write(&cache_path, format!("{pretty}\n").as_bytes())
                .map_err(|e| format!("failed to write cache {}: {e}", cache_path.display()))?;

            if !no_notify {
                if let Ok(alert_state_path) = default_alert_state_path() {
                    let _ = alerts::dispatch_due_alerts(
                        &snapshot,
                        &cfg.alerts,
                        &alert_state_path,
                        Utc::now().timestamp(),
                        eff_lang,
                    );
                }
            }

            if json_out {
                println!("{pretty}");
            } else {
                println!(
                    "fetched: {} {:.1}°C {} ({})",
                    snapshot.city,
                    snapshot.current.temp_c,
                    snapshot.current.condition_text,
                    snapshot.provider_label
                );
            }
            Ok(())
        }
        "status" => {
            let mut format = "text";
            let mut lang: Option<&'static str> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--json" => format = "json",
                    "--format" => {
                        i += 1;
                        let val = args
                            .get(i)
                            .ok_or("--format requires text, json, or waybar")?;
                        format = match val.trim().to_ascii_lowercase().as_str() {
                            "text" => "text",
                            "json" => "json",
                            "waybar" => "waybar",
                            other => {
                                return Err(format!(
                                    "unknown --format '{other}' (expected text, json, or waybar)"
                                ))
                            }
                        };
                    }
                    "--lang" => {
                        i += 1;
                        let val = args.get(i).ok_or("--lang requires zh or en")?;
                        lang = Some(parse_lang(val)?);
                    }
                    other => return Err(format!("unknown flag for status: {other}")),
                }
                i += 1;
            }
            let raw = fs::read_to_string(&cache_path)
                .map_err(|e| format!("no cached weather at {}: {e}", cache_path.display()))?;
            let snap: WeatherSnapshot =
                serde_json::from_str(&raw).map_err(|e| format!("corrupt cache JSON: {e}"))?;
            match format {
                "json" => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                    );
                }
                "waybar" => {
                    let eff_lang = lang.unwrap_or_else(alerts::detect_system_lang);
                    let payload = format_waybar_json(&snap, eff_lang);
                    println!(
                        "{}",
                        serde_json::to_string(&payload).map_err(|e| e.to_string())?
                    );
                }
                _ => {
                    let age = (Utc::now().timestamp() - snap.fetched_at_unix).max(0);
                    println!(
                        "{}: {:.1}°C {} (体感 {:.1}°C, 湿度 {}%, 数据源 {}, 更新于 {}s 前)",
                        snap.city,
                        snap.current.temp_c,
                        snap.current.condition_text,
                        snap.current.feels_like_c,
                        snap.current.humidity_percent,
                        snap.provider_label,
                        age
                    );
                }
            }
            Ok(())
        }
        "get-config" => {
            if args.len() > 1 {
                return Err(format!("unknown flag for get-config: {}", args[1]));
            }
            let cfg = load_or_init_config(&cfg_path)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "check-config" => {
            if args.len() > 1 {
                return Err(format!("unknown flag for check-config: {}", args[1]));
            }
            let cfg = load_or_init_config(&cfg_path)?;
            validate_config(&cfg)?;
            println!(
                "config ok: {} ({:.4}, {:.4}) tz={} provider={:?}",
                cfg.city, cfg.latitude, cfg.longitude, cfg.timezone, cfg.provider
            );
            Ok(())
        }
        "search-city" => {
            let mut json_out = false;
            let mut lang = "zh";
            let mut query: Vec<&str> = Vec::new();
            let mut literal = false;
            let mut i = 1;
            while i < args.len() {
                let arg = args[i].as_str();
                if !literal {
                    match arg {
                        "--" => {
                            literal = true;
                            i += 1;
                            continue;
                        }
                        "--json" => {
                            json_out = true;
                            i += 1;
                            continue;
                        }
                        "--lang" => {
                            i += 1;
                            let val = args.get(i).ok_or("--lang requires zh or en")?;
                            lang = parse_lang(val)?;
                            i += 1;
                            continue;
                        }
                        other if other.starts_with("--") => {
                            return Err(format!("unknown flag for search-city: {other}"));
                        }
                        _ => {}
                    }
                }
                query.push(arg);
                i += 1;
            }
            let q = query.join(" ");
            let results = providers::search_city(&q, lang)?;
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string(&results).map_err(|e| e.to_string())?
                );
            } else if results.is_empty() {
                println!("no results for: {q}");
            } else {
                for r in results {
                    println!(
                        "{} ({}, {}) [{:.4}, {:.4}] tz={}",
                        r.name, r.admin1, r.country, r.latitude, r.longitude, r.timezone
                    );
                }
            }
            Ok(())
        }
        "set-location" | "set-config" => {
            let mut cfg = load_or_init_config(&cfg_path)?;
            let orig_city = cfg.city.clone();
            let mut fetch_after = false;
            let mut updated_refresh_mins: Option<u64> = None;
            let mut city_changed = false;
            let mut set_city_zh = false;
            let mut set_city_en = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--name" | "--city" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city requires a value")?
                            .trim()
                            .to_string();
                        if v.is_empty() {
                            return Err("--city must not be empty".to_string());
                        }
                        cfg.city = v;
                        city_changed = cfg.city != orig_city;
                    }
                    "--city-zh" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city-zh requires a value")?
                            .trim()
                            .to_string();
                        cfg.city_zh = (!v.is_empty()).then_some(v);
                        set_city_zh = true;
                    }
                    "--city-en" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city-en requires a value")?
                            .trim()
                            .to_string();
                        cfg.city_en = (!v.is_empty()).then_some(v);
                        set_city_en = true;
                    }
                    "--lat" => {
                        i += 1;
                        let v = args.get(i).ok_or("--lat requires a value")?;
                        let lat = v.parse::<f64>().map_err(|_| format!("invalid lat: {v}"))?;
                        if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
                            return Err(format!("lat out of range [-90, 90]: {v}"));
                        }
                        cfg.latitude = lat;
                    }
                    "--lon" => {
                        i += 1;
                        let v = args.get(i).ok_or("--lon requires a value")?;
                        let lon = v.parse::<f64>().map_err(|_| format!("invalid lon: {v}"))?;
                        if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
                            return Err(format!("lon out of range [-180, 180]: {v}"));
                        }
                        cfg.longitude = lon;
                    }
                    "--tz" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--tz requires a value")?
                            .trim()
                            .to_string();
                        if v.is_empty() {
                            return Err("--tz must not be empty".to_string());
                        }
                        cfg.timezone = v;
                    }
                    "--provider" => {
                        i += 1;
                        let v = args.get(i).ok_or("--provider requires a value")?;
                        cfg.provider = match v.as_str() {
                            "open-meteo" => ProviderKind::OpenMeteo,
                            "qweather" => ProviderKind::Qweather,
                            other => return Err(format!("unknown provider: {other}")),
                        };
                    }
                    "--model" => {
                        i += 1;
                        cfg.open_meteo_model =
                            args.get(i).ok_or("--model requires a value")?.clone();
                    }
                    "--qweather-host" => {
                        i += 1;
                        let v = args.get(i).ok_or("--qweather-host requires a value")?;
                        let trimmed = v.trim();
                        if trimmed.is_empty() {
                            cfg.qweather.host.clear();
                        } else {
                            cfg.qweather.host = providers::qweather::sanitize_host(trimmed)?;
                        }
                    }
                    "--qweather-key" => {
                        i += 1;
                        cfg.qweather.api_key = args
                            .get(i)
                            .ok_or("--qweather-key requires a value")?
                            .trim()
                            .to_string();
                    }
                    "--qweather-key-stdin" => {
                        use std::io::Read;
                        const MAX_KEY_BYTES: usize = 4096;
                        let mut raw = Vec::new();
                        std::io::stdin()
                            .take((MAX_KEY_BYTES + 1) as u64)
                            .read_to_end(&mut raw)
                            .map_err(|e| format!("failed to read --qweather-key-stdin: {e}"))?;
                        if raw.len() > MAX_KEY_BYTES {
                            return Err(format!(
                                "--qweather-key-stdin exceeds maximum length of {MAX_KEY_BYTES} bytes"
                            ));
                        }
                        if raw.contains(&0) {
                            return Err(
                                "--qweather-key-stdin must not contain NUL bytes".to_string()
                            );
                        }
                        let buf = String::from_utf8(raw)
                            .map_err(|_| "--qweather-key-stdin must be valid UTF-8".to_string())?;
                        cfg.qweather.api_key = buf.trim().to_string();
                    }
                    "--qweather-monthly-limit" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--qweather-monthly-limit requires an integer")?;
                        let parsed = v
                            .parse::<u32>()
                            .map_err(|_| format!("invalid --qweather-monthly-limit: {v}"))?;
                        cfg.qweather.monthly_limit = if parsed == 0 {
                            0
                        } else {
                            parsed.clamp(100, 500_000)
                        };
                    }
                    "--refresh-minutes" => {
                        i += 1;
                        let v = args.get(i).ok_or("--refresh-minutes requires a value")?;
                        let mins = v
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --refresh-minutes: {v}"))?
                            .clamp(5, 180);
                        cfg.refresh_minutes = mins;
                        updated_refresh_mins = Some(mins);
                    }
                    "--alerts" => {
                        i += 1;
                        let v = args.get(i).ok_or("--alerts requires on or off")?;
                        cfg.alerts.enabled = match v.trim().to_ascii_lowercase().as_str() {
                            "on" | "true" | "1" => true,
                            "off" | "false" | "0" => false,
                            other => {
                                return Err(format!(
                                    "invalid --alerts '{other}' (expected on or off)"
                                ))
                            }
                        };
                    }
                    "--alert-cooldown" => {
                        i += 1;
                        let v = args.get(i).ok_or("--alert-cooldown requires minutes")?;
                        let mins = v
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --alert-cooldown: {v}"))?
                            .clamp(15, 1440);
                        cfg.alerts.cooldown_minutes = mins;
                    }
                    "--save-bookmark" => {
                        // Applied after loop once all city/coord flags are parsed
                        cfg.saved_locations.reserve(0);
                    }
                    "--fetch" => fetch_after = true,
                    other => return Err(format!("unknown flag: {other}")),
                }
                i += 1;
            }
            if city_changed {
                if !set_city_zh {
                    cfg.city_zh = None;
                }
                if !set_city_en {
                    cfg.city_en = None;
                }
            }
            if args.iter().any(|a| a == "--save-bookmark") {
                let cur_loc = cfg.current_location();
                cfg.upsert_saved_location(cur_loc)?;
            }
            save_config(&cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            if let Some(mins) = updated_refresh_mins {
                if let Err(e) = sync_systemd_timer_interval(&cfg_path, mins) {
                    eprintln!("warning: failed to sync systemd timer interval: {e}");
                }
            }
            if fetch_after {
                let mut snapshot = providers::fetch_weather(&cfg)?;
                attach_saved_locations(&mut snapshot, &cfg);
                let pretty = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
                atomic_write(&cache_path, format!("{pretty}\n").as_bytes())
                    .map_err(|e| format!("failed to write cache: {e}"))?;
                println!(
                    "saved+fetched: {} {:.1}°C {} ({})",
                    snapshot.city,
                    snapshot.current.temp_c,
                    snapshot.current.condition_text,
                    snapshot.provider_label
                );
            } else {
                let _ = sync_saved_locations_into_cache(&cache_path, &cfg);
                println!(
                    "saved: {} ({:.4}, {:.4}) tz={} provider={:?}",
                    cfg.city, cfg.latitude, cfg.longitude, cfg.timezone, cfg.provider
                );
            }
            Ok(())
        }
        "locations" => run_locations(&args[1..], &cfg_path, &cache_path),
        "check-alerts" => run_check_alerts(&args[1..], &cfg_path, &cache_path),
        "auto-locate" => {
            let mut apply = false;
            let mut fetch_after = false;
            let mut json_out = false;
            let mut lang = "zh";
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--apply" => apply = true,
                    "--fetch" => fetch_after = true,
                    "--json" => json_out = true,
                    "--lang" => {
                        i += 1;
                        let val = args.get(i).ok_or("--lang requires zh or en")?;
                        lang = parse_lang(val)?;
                    }
                    other => return Err(format!("unknown flag: {other}")),
                }
                i += 1;
            }
            let loc = providers::auto_locate(lang)?;
            let mut cfg = load_or_init_config(&cfg_path)?;
            if apply {
                apply_location_to_config(&mut cfg, &loc);
                save_config(&cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            }
            if fetch_after {
                let mut target_cfg = cfg.clone();
                if !apply {
                    apply_location_to_config(&mut target_cfg, &loc);
                }
                let mut snapshot = providers::fetch_weather(&target_cfg)?;
                attach_saved_locations(&mut snapshot, &target_cfg);
                let pretty = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
                atomic_write(&cache_path, format!("{pretty}\n").as_bytes())
                    .map_err(|e| format!("failed to write cache: {e}"))?;
            }
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string(&loc).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "{} ({}, {}) [{:.4}, {:.4}] tz={} via {}{}",
                    loc.city,
                    loc.region,
                    loc.country,
                    loc.latitude,
                    loc.longitude,
                    loc.timezone,
                    loc.source,
                    if apply { " [applied]" } else { "" }
                );
            }
            Ok(())
        }
        "doctor" => {
            let mut json_out = false;
            for flag in &args[1..] {
                match flag.as_str() {
                    "--json" => json_out = true,
                    other => return Err(format!("unknown flag for doctor: {other}")),
                }
            }
            run_doctor(&cfg_path, &cache_path, json_out)
        }
        other => Err(format!("unknown subcommand: {other}")),
    }
}

fn validate_config(cfg: &config::AppConfig) -> Result<(), String> {
    if cfg.city.trim().is_empty() {
        return Err("config city is empty".to_string());
    }
    if !cfg.latitude.is_finite() || !(-90.0..=90.0).contains(&cfg.latitude) {
        return Err(format!("config latitude out of range: {}", cfg.latitude));
    }
    if !cfg.longitude.is_finite() || !(-180.0..=180.0).contains(&cfg.longitude) {
        return Err(format!("config longitude out of range: {}", cfg.longitude));
    }
    if cfg.timezone.trim().is_empty() {
        return Err("config timezone is empty".to_string());
    }
    if cfg.provider == ProviderKind::Qweather {
        if cfg.qweather.api_key.trim().is_empty() {
            return Err("QWeather API key is not configured".to_string());
        }
        providers::qweather::sanitize_host(&cfg.qweather.host)?;
    }
    Ok(())
}

fn read_fresh_cache(
    path: &Path,
    cfg: &config::AppConfig,
    max_age_secs: i64,
) -> Option<WeatherSnapshot> {
    let raw = fs::read_to_string(path).ok()?;
    let snap: WeatherSnapshot = serde_json::from_str(&raw).ok()?;
    if snap.provider != cfg.provider
        || snap.city != cfg.city
        || (snap.latitude - cfg.latitude).abs() > 1e-3
        || (snap.longitude - cfg.longitude).abs() > 1e-3
    {
        return None;
    }
    let age = Utc::now().timestamp() - snap.fetched_at_unix;
    if age >= 0 && age <= max_age_secs {
        Some(snap)
    } else {
        None
    }
}

fn parse_lang(val: &str) -> Result<&'static str, String> {
    let low = val.trim().to_ascii_lowercase();
    if low == "en" || low.starts_with("en_") || low.starts_with("en-") {
        Ok("en")
    } else if low == "zh" || low.starts_with("zh_") || low.starts_with("zh-") {
        Ok("zh")
    } else {
        Err(format!("invalid --lang '{val}' (expected zh or en)"))
    }
}

fn apply_location_to_config(
    cfg: &mut config::AppConfig,
    loc: &providers::locate::AutoLocateResult,
) {
    cfg.city = loc.city.clone();
    cfg.city_zh = loc.city_zh.clone();
    cfg.city_en = loc.city_en.clone();
    cfg.latitude = loc.latitude;
    cfg.longitude = loc.longitude;
    cfg.timezone = loc.timezone.clone();
}

#[cfg(target_os = "linux")]
fn sync_systemd_timer_interval(cfg_path: &Path, minutes: u64) -> Result<(), String> {
    // Only touch the systemd timer drop-in next to the active XDG config dir
    // when the base timer unit actually exists there (skips isolated test sandboxes).
    let xdg_cfg = cfg_path
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| "cannot resolve config root".to_string())?;
    let unit_dir = xdg_cfg.join("systemd").join("user");
    if !unit_dir.join("simple-weather-rs.timer").exists() {
        return Ok(());
    }
    let dropin_dir = unit_dir.join("simple-weather-rs.timer.d");
    let dropin_path = dropin_dir.join("interval.conf");
    let body = format!(
        "# Managed by weatherctl set-config --refresh-minutes\n[Timer]\nOnUnitActiveSec=\nOnUnitActiveSec={minutes}min\n"
    );
    atomic_write(&dropin_path, body.as_bytes()).map_err(|e| e.to_string())?;
    for args in [
        &["--user", "daemon-reload"][..],
        &["--user", "try-restart", "simple-weather-rs.timer"][..],
    ] {
        let out = process::Command::new("systemctl")
            .args(args)
            .output()
            .map_err(|e| format!("systemctl {:?} spawn failed: {e}", args))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("systemctl {:?} failed: {}", args, err.trim()));
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn sync_systemd_timer_interval(_cfg_path: &Path, _minutes: u64) -> Result<(), String> {
    Ok(())
}

fn waybar_icon_emoji(icon_name: &str) -> (&'static str, &'static str) {
    match icon_name {
        "weather-clear-symbolic" => ("☀️", "clear"),
        "weather-clear-night-symbolic" => ("🌙", "clear-night"),
        "weather-few-clouds-symbolic" => ("⛅", "few-clouds"),
        "weather-few-clouds-night-symbolic" => ("☁️", "few-clouds-night"),
        "weather-overcast-symbolic" => ("☁️", "overcast"),
        "weather-fog-symbolic" => ("🌫️", "fog"),
        "weather-showers-scattered-symbolic" => ("🌦️", "showers-scattered"),
        "weather-showers-symbolic" => ("🌧️", "showers"),
        "weather-snow-symbolic" => ("❄️", "snow"),
        "weather-storm-symbolic" => ("⛈️", "storm"),
        _ => ("⛅", "unknown"),
    }
}

fn format_waybar_json(snap: &WeatherSnapshot, lang: &str) -> serde_json::Value {
    let is_en = lang == "en";
    let city = if is_en {
        snap.city_en
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&snap.city)
    } else {
        snap.city_zh
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&snap.city)
    };
    let (emoji, slug) = waybar_icon_emoji(&snap.current.icon_name);
    let temp_round = snap.current.temp_c.round() as i64;
    let text = format!("{emoji} {temp_round}°");

    let mut lines = Vec::new();
    lines.push(format!("{city} · {}", snap.current.condition_text));
    if is_en {
        lines.push(format!(
            "Temp {:.1}°C · Feels {:.1}°C · Humidity {}%",
            snap.current.temp_c, snap.current.feels_like_c, snap.current.humidity_percent
        ));
        lines.push(format!(
            "Wind {:.0} km/h · Pressure {:.0} hPa",
            snap.current.wind_speed_kmh, snap.current.pressure_hpa
        ));
    } else {
        lines.push(format!(
            "气温 {:.1}°C · 体感 {:.1}°C · 湿度 {}%",
            snap.current.temp_c, snap.current.feels_like_c, snap.current.humidity_percent
        ));
        lines.push(format!(
            "风速 {:.0} km/h · 气压 {:.0} hPa",
            snap.current.wind_speed_kmh, snap.current.pressure_hpa
        ));
    }
    if let Some(aq) = &snap.current.air_quality {
        if let Some(pm25) = aq.pm2_5 {
            lines.push(format!("AQI {} · PM2.5 {:.1}", aq.aqi, pm25));
        } else {
            lines.push(format!("AQI {}", aq.aqi));
        }
    }
    for warn in &snap.official_warnings {
        lines.push(format!("⚠ {}", warn.headline));
    }
    lines.push(if is_en {
        format!("Source: {}", snap.provider_label)
    } else {
        format!("数据源: {}", snap.provider_label)
    });

    let mut classes = vec!["weather".to_string(), format!("weather-{slug}")];
    if let Some(first) = snap.official_warnings.first() {
        classes.push("warning".to_string());
        let color = first.level_color.trim().to_ascii_lowercase();
        if !color.is_empty() {
            classes.push(format!("warning-{color}"));
        }
    }

    serde_json::json!({
        "text": text,
        "alt": slug,
        "tooltip": lines.join("\n"),
        "class": classes,
    })
}

fn run_doctor(cfg_path: &Path, cache_path: &Path, json_out: bool) -> Result<(), String> {
    let cfg = load_or_init_config(cfg_path)?;
    #[cfg(unix)]
    let cfg_mode = {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(cfg_path)
            .ok()
            .map(|m| format!("{:04o}", m.permissions().mode() & 0o777))
    };
    #[cfg(not(unix))]
    let cfg_mode: Option<String> = None;

    let cache_snap = fs::read_to_string(cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<WeatherSnapshot>(&raw).ok());
    let cache_age_secs = cache_snap
        .as_ref()
        .map(|s| (Utc::now().timestamp() - s.fetched_at_unix).max(0));

    let (qw_month, qw_used) = providers::qweather::current_quota_snapshot();

    if json_out {
        let report = serde_json::json!({
            "config_path": cfg_path.display().to_string(),
            "config_mode": cfg_mode,
            "city": cfg.city,
            "provider": cfg.provider,
            "refresh_minutes": cfg.refresh_minutes,
            "qweather_quota_month": qw_month,
            "qweather_quota_used": qw_used,
            "qweather_quota_limit": cfg.qweather.monthly_limit,
            "cache_path": cache_path.display().to_string(),
            "cache_present": cache_snap.is_some(),
            "cache_age_secs": cache_age_secs,
            "schema_version": cache_snap.as_ref().map(|s| s.schema_version),
            "has_air_quality": cache_snap.as_ref().and_then(|s| s.current.air_quality.as_ref()).is_some(),
            "current_uv": cache_snap.as_ref().map(|s| s.current.uv_index),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "config: {} (mode={}) city={} provider={:?} refresh={}min qweather_quota={}/{}(month={})",
            cfg_path.display(),
            cfg_mode.as_deref().unwrap_or("n/a"),
            cfg.city,
            cfg.provider,
            cfg.refresh_minutes,
            qw_used,
            cfg.qweather.monthly_limit,
            qw_month
        );
        if let Some(snap) = cache_snap {
            let aqi_str = snap
                .current
                .air_quality
                .as_ref()
                .map(|a| format!("AQI {} (PM2.5 {:.1})", a.aqi, a.pm2_5.unwrap_or(0.0)))
                .unwrap_or_else(|| "none".to_string());
            println!(
                "cache: schema=v{} age={}s uv={:.1} aqi={aqi_str}",
                snap.schema_version,
                cache_age_secs.unwrap_or(0),
                snap.current.uv_index
            );
        } else {
            println!("cache: missing ({})", cache_path.display());
        }
    }
    Ok(())
}

fn attach_saved_locations(snapshot: &mut WeatherSnapshot, cfg: &AppConfig) {
    snapshot.saved_locations = cfg.saved_locations.clone();
    snapshot.active_location_index = cfg.active_location_index();
}

fn sync_saved_locations_into_cache(cache_path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let raw = match fs::read_to_string(cache_path) {
        Ok(r) => r,
        Err(_) => return Ok(()),
    };
    let mut snap: WeatherSnapshot = match serde_json::from_str(&raw) {
        Ok(s) => s,
        Err(_) => return Ok(()),
    };
    attach_saved_locations(&mut snap, cfg);
    let pretty = serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?;
    atomic_write(cache_path, format!("{pretty}\n").as_bytes())
        .map_err(|e| format!("failed to update cache bookmarks: {e}"))
}

fn run_locations(args: &[String], cfg_path: &Path, cache_path: &Path) -> Result<(), String> {
    if args.is_empty() {
        return Err(
            "locations requires a subcommand: list | save-current | add | remove | select"
                .to_string(),
        );
    }
    let mut cfg = load_or_init_config(cfg_path)?;
    match args[0].as_str() {
        "list" => {
            let mut json_out = false;
            for flag in &args[1..] {
                match flag.as_str() {
                    "--json" => json_out = true,
                    other => return Err(format!("unknown flag for locations list: {other}")),
                }
            }
            let active_idx = cfg.active_location_index();
            if json_out {
                let payload = serde_json::json!({
                    "active_index": active_idx,
                    "locations": cfg.saved_locations,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else if cfg.saved_locations.is_empty() {
                println!("no saved locations");
            } else {
                for (i, loc) in cfg.saved_locations.iter().enumerate() {
                    let marker = if active_idx == Some(i) { "*" } else { " " };
                    println!(
                        "{marker} [{i}] {} ({:.4}, {:.4}) tz={}",
                        loc.city, loc.latitude, loc.longitude, loc.timezone
                    );
                }
            }
            Ok(())
        }
        "save-current" => {
            if args.len() > 1 {
                return Err(format!(
                    "unexpected argument for locations save-current: {}",
                    args[1]
                ));
            }
            let cur = cfg.current_location();
            let idx = cfg.upsert_saved_location(cur)?;
            save_config(cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            sync_saved_locations_into_cache(cache_path, &cfg)?;
            println!("bookmarked [{}]: {}", idx, cfg.saved_locations[idx].city);
            Ok(())
        }
        "add" => {
            let mut city: Option<String> = None;
            let mut city_zh: Option<String> = None;
            let mut city_en: Option<String> = None;
            let mut lat: Option<f64> = None;
            let mut lon: Option<f64> = None;
            let mut tz = "auto".to_string();
            let mut select = false;
            let mut fetch_after = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--city" | "--name" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city requires a value")?
                            .trim()
                            .to_string();
                        if v.is_empty() {
                            return Err("--city must not be empty".to_string());
                        }
                        city = Some(v);
                    }
                    "--city-zh" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city-zh requires a value")?
                            .trim()
                            .to_string();
                        city_zh = (!v.is_empty()).then_some(v);
                    }
                    "--city-en" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--city-en requires a value")?
                            .trim()
                            .to_string();
                        city_en = (!v.is_empty()).then_some(v);
                    }
                    "--lat" => {
                        i += 1;
                        let v = args.get(i).ok_or("--lat requires a value")?;
                        lat = Some(v.parse::<f64>().map_err(|_| format!("invalid lat: {v}"))?);
                    }
                    "--lon" => {
                        i += 1;
                        let v = args.get(i).ok_or("--lon requires a value")?;
                        lon = Some(v.parse::<f64>().map_err(|_| format!("invalid lon: {v}"))?);
                    }
                    "--tz" => {
                        i += 1;
                        let v = args
                            .get(i)
                            .ok_or("--tz requires a value")?
                            .trim()
                            .to_string();
                        if !v.is_empty() {
                            tz = v;
                        }
                    }
                    "--select" => select = true,
                    "--fetch" => fetch_after = true,
                    other => return Err(format!("unknown flag for locations add: {other}")),
                }
                i += 1;
            }
            let loc = SavedLocationBrief {
                city: city.ok_or("locations add requires --city")?,
                city_zh,
                city_en,
                latitude: lat.ok_or("locations add requires --lat")?,
                longitude: lon.ok_or("locations add requires --lon")?,
                timezone: tz,
            };
            let idx = cfg.upsert_saved_location(loc)?;
            if select {
                cfg.select_saved_location(idx)?;
            }
            save_config(cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            if select && fetch_after {
                let mut snapshot = providers::fetch_weather(&cfg)?;
                attach_saved_locations(&mut snapshot, &cfg);
                let pretty = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
                atomic_write(cache_path, format!("{pretty}\n").as_bytes())
                    .map_err(|e| format!("failed to write cache: {e}"))?;
                println!("added+selected [{}]: {}", idx, snapshot.city);
            } else {
                sync_saved_locations_into_cache(cache_path, &cfg)?;
                println!("added [{}]: {}", idx, cfg.saved_locations[idx].city);
            }
            Ok(())
        }
        "remove" => {
            let idx_str = args.get(1).ok_or("locations remove requires <index>")?;
            if args.len() > 2 {
                return Err(format!(
                    "unexpected argument for locations remove: {}",
                    args[2]
                ));
            }
            let idx = idx_str
                .parse::<usize>()
                .map_err(|_| format!("invalid location index: {idx_str}"))?;
            let removed = cfg.remove_saved_location(idx)?;
            save_config(cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            sync_saved_locations_into_cache(cache_path, &cfg)?;
            println!("removed [{}]: {}", idx, removed.city);
            Ok(())
        }
        "select" => {
            let idx_str = args.get(1).ok_or("locations select requires <index>")?;
            let idx = idx_str
                .parse::<usize>()
                .map_err(|_| format!("invalid location index: {idx_str}"))?;
            let mut fetch_after = false;
            let mut no_notify = false;
            for flag in &args[2..] {
                match flag.as_str() {
                    "--fetch" => fetch_after = true,
                    "--no-notify" => no_notify = true,
                    other => return Err(format!("unknown flag for locations select: {other}")),
                }
            }
            let selected = cfg.select_saved_location(idx)?;
            save_config(cfg_path, &cfg).map_err(|e| format!("failed to save config: {e}"))?;
            if fetch_after {
                let mut snapshot = providers::fetch_weather(&cfg)?;
                attach_saved_locations(&mut snapshot, &cfg);
                let pretty = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
                atomic_write(cache_path, format!("{pretty}\n").as_bytes())
                    .map_err(|e| format!("failed to write cache: {e}"))?;
                if !no_notify {
                    if let Ok(alert_state_path) = default_alert_state_path() {
                        let _ = alerts::dispatch_due_alerts(
                            &snapshot,
                            &cfg.alerts,
                            &alert_state_path,
                            Utc::now().timestamp(),
                            alerts::detect_system_lang(),
                        );
                    }
                }
                println!(
                    "selected+fetched [{}]: {} {:.1}°C",
                    idx, snapshot.city, snapshot.current.temp_c
                );
            } else {
                sync_saved_locations_into_cache(cache_path, &cfg)?;
                println!("selected [{}]: {}", idx, selected.city);
            }
            Ok(())
        }
        other => Err(format!("unknown locations subcommand: {other}")),
    }
}

fn run_check_alerts(args: &[String], cfg_path: &Path, cache_path: &Path) -> Result<(), String> {
    let mut json_out = false;
    let mut send = false;
    let mut force_test = false;
    let mut lang: Option<&'static str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--send" => send = true,
            "--force-test" => force_test = true,
            "--lang" => {
                i += 1;
                let val = args.get(i).ok_or("--lang requires zh or en")?;
                lang = Some(parse_lang(val)?);
            }
            other => return Err(format!("unknown flag for check-alerts: {other}")),
        }
        i += 1;
    }
    let eff_lang = lang.unwrap_or_else(alerts::detect_system_lang);
    let cfg = load_or_init_config(cfg_path)?;

    if force_test {
        let is_en = eff_lang == "en";
        let sample = alerts::WeatherAlert {
            category: "test".to_string(),
            icon: "weather-showers-symbolic".to_string(),
            title: if is_en {
                format!(
                    "{} · Weather Alerts Ready",
                    cfg.city_en.as_deref().unwrap_or(&cfg.city)
                )
            } else {
                format!(
                    "{} · 变天提醒已就绪",
                    cfg.city_zh.as_deref().unwrap_or(&cfg.city)
                )
            },
            body: if is_en {
                format!(
                    "Zero-resident alerts active (cooldown {} min).",
                    cfg.alerts.cooldown_minutes
                )
            } else {
                format!(
                    "零常驻桌面提醒已启用（同类冷却 {} 分钟）。",
                    cfg.alerts.cooldown_minutes
                )
            },
            dedup_key: None,
            critical: false,
        };
        if send {
            alerts::send_desktop_notification(&sample, eff_lang)?;
        }
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&[&sample]).map_err(|e| e.to_string())?
            );
        } else {
            println!("{}: {}", sample.title, sample.body);
        }
        return Ok(());
    }

    let raw = fs::read_to_string(cache_path)
        .map_err(|_| format!("no cache at {}", cache_path.display()))?;
    let snap: WeatherSnapshot =
        serde_json::from_str(&raw).map_err(|e| format!("corrupt cache JSON: {e}"))?;

    let active = if send {
        let state_path = default_alert_state_path()?;
        alerts::dispatch_due_alerts(
            &snap,
            &cfg.alerts,
            &state_path,
            Utc::now().timestamp(),
            eff_lang,
        )
    } else {
        alerts::evaluate_alerts(&snap, &cfg.alerts, eff_lang)
    };

    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&active).map_err(|e| e.to_string())?
        );
    } else if active.is_empty() {
        println!("no active alerts");
    } else {
        for a in &active {
            println!("[{}] {} — {}", a.category, a.title, a.body);
        }
    }
    Ok(())
}

fn print_help() {
    println!(
        "weatherctl - oneshot Rust weather backend\n\n\
         USAGE:\n  \
           weatherctl fetch [--force] [--locate] [--no-notify] [--lang zh|en] [--max-age-secs N] [--json]\n  \
           weatherctl status [--json | --format text|json|waybar] [--lang zh|en]\n  \
           weatherctl doctor [--json]\n  \
           weatherctl search-city <QUERY> [--lang zh|en] [--json]\n  \
           weatherctl auto-locate [--apply] [--fetch] [--lang zh|en] [--json]\n  \
           weatherctl locations <list [--json] | save-current | add --city NAME --lat LAT --lon LON [--city-zh Z] [--city-en E] [--tz TZ] [--select] [--fetch] | remove IDX | select IDX [--fetch] [--no-notify]>\n  \
           weatherctl check-alerts [--json] [--send] [--force-test] [--lang zh|en]\n  \
           weatherctl get-config\n  \
           weatherctl check-config\n  \
           weatherctl set-config [--city NAME] [--city-zh NAME] [--city-en NAME] [--lat LAT] [--lon LON] [--tz TZ] [--provider open-meteo|qweather] [--model M] [--qweather-host H] [--qweather-key K | --qweather-key-stdin] [--refresh-minutes N] [--alerts on|off] [--alert-cooldown MINS] [--save-bookmark] [--fetch]\n  \
           weatherctl --version"
    );
}
