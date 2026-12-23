//! Industry-standard compliance tests for `weatherctl`:
//! - Freedesktop XDG Base Directory Specification (relative/empty/unset env handling)
//! - OWASP Input Validation & Big List of Naughty Strings (BLNS) CLI round-trips
//! - Secret hygiene (`--qweather-key-stdin` bounds, NUL/UTF-8 rejection, 0600 permissions)
//! - Global geography edge cases (Poles, Equator, Antimeridian ±180°, Southern/Western Hemispheres)
//! - Concurrent atomic write safety (zero partial JSON, zero stale temp files)
//! - Non-systemd Linux distribution resilience

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct StdSandbox {
    root: PathBuf,
    home: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
}

impl StdSandbox {
    fn new(tag: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "simple-weather-rs-std-{tag}-{}-{id}",
            std::process::id()
        ));
        let home = root.join("home");
        let config_home = root.join("config");
        let cache_home = root.join("cache");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&config_home).unwrap();
        fs::create_dir_all(&cache_home).unwrap();
        Self {
            root,
            home,
            config_home,
            cache_home,
        }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_weatherctl"));
        c.args(args)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home);
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).output().expect("spawn weatherctl")
    }
}

impl Drop for StdSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn xdg_base_dir_spec_relative_and_empty_vars_fall_back_to_home() {
    for bad_xdg in ["", "   ", ".", "./rel", "../escape", "relative/path"] {
        let sb = StdSandbox::new("xdg");
        let out = Command::new(env!("CARGO_BIN_EXE_weatherctl"))
            .args(["get-config"])
            .env("HOME", &sb.home)
            .env("USERPROFILE", &sb.home)
            .env_remove("APPDATA")
            .env_remove("LOCALAPPDATA")
            .env("XDG_CONFIG_HOME", bad_xdg)
            .env("XDG_CACHE_HOME", bad_xdg)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "XDG fallback failed for '{bad_xdg}': {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let expected_cfg = if cfg!(target_os = "macos") {
            sb.home
                .join("Library/Application Support/simple-weather-rs/config.json")
        } else {
            sb.home.join(".config/simple-weather-rs/config.json")
        };
        assert!(
            expected_cfg.exists(),
            "relative/empty XDG_CONFIG_HOME='{bad_xdg}' must fall back to {}",
            expected_cfg.display()
        );
    }

    // Unset HOME/Windows profile vars + relative/unset XDG must refuse /tmp fallback
    let out = Command::new(env!("CARGO_BIN_EXE_weatherctl"))
        .args(["get-config"])
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .env_remove("APPDATA")
        .env_remove("LOCALAPPDATA")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME")
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "must refuse running without HOME or absolute XDG_CONFIG_HOME"
    );
}

#[test]
fn owasp_blns_city_names_roundtrip_and_host_injection_rejected() {
    let sb = StdSandbox::new("owasp-blns");

    let blns_cities = [
        "$(id); rm -rf /",
        "`whoami` && echo pwned",
        "<script>alert(1)</script>&<b>\"'</b>",
        "' OR '1'='1' --",
        "../../../../etc/passwd",
        "\u{202E}rtl-city",
        "zero\u{200B}width\u{200D}city",
        "👨‍👩‍👧‍👦 Tokyo 🗼",
        "𠀀𠀁 新疆乌鲁木齐",
        "Reykjavík / Санкт-Петербург / الرياض",
    ];

    for city in blns_cities {
        let set_out = sb.run(&["set-config", "--city", city]);
        assert!(
            set_out.status.success(),
            "BLNS city '{city}' failed: {}",
            String::from_utf8_lossy(&set_out.stderr)
        );
        let get_out = sb.run(&["get-config"]);
        assert!(get_out.status.success());
        let parsed: serde_json::Value = serde_json::from_slice(&get_out.stdout).unwrap();
        assert_eq!(parsed["city"], city);
    }

    // OWASP SSRF / CRLF / path-traversal / authority injection on --qweather-host
    for bad_host in [
        "https://evil.example/path",
        "evil.example/api/v7",
        "user@evil.example",
        "evil.example?foo=bar",
        "evil.example#frag",
        "evil.example\r\nX-Injected: true",
        "evil example.com",
        "../etc/passwd",
        "evil.example\\share",
    ] {
        let out = sb.run(&["set-config", "--qweather-host", bad_host]);
        assert!(
            !out.status.success(),
            "expected --qweather-host '{bad_host}' to be rejected"
        );
    }
}

#[test]
fn qweather_key_stdin_strict_bounds_and_encoding() {
    let sb = StdSandbox::new("stdin-bounds");

    let run_stdin = |bytes: &[u8]| -> Output {
        let mut child = sb
            .cmd(&["set-config", "--qweather-key-stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.as_mut().unwrap().write_all(bytes);
        drop(child.stdin.take());
        child.wait_with_output().unwrap()
    };

    // Exact 4096 bytes succeeds
    let exact = vec![b'k'; 4096];
    let ok = run_stdin(&exact);
    assert!(ok.status.success(), "4096-byte key must succeed");

    // 4097 bytes rejected
    let too_big = vec![b'k'; 4097];
    assert!(
        !run_stdin(&too_big).status.success(),
        "4097-byte key must be rejected"
    );

    // NUL byte rejected
    assert!(
        !run_stdin(b"abc\0def").status.success(),
        "NUL byte in key must be rejected"
    );

    // Invalid UTF-8 rejected
    assert!(
        !run_stdin(&[0xff, 0xfe, 0x01]).status.success(),
        "invalid UTF-8 key must be rejected"
    );

    // Empty stdin clears key cleanly
    assert!(run_stdin(b"").status.success(), "empty stdin clears key");
    let cfg: serde_json::Value = serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
    assert_eq!(cfg["qweather"]["api_key"], "");
}

#[test]
fn global_geography_boundaries_poles_antimeridian_hemispheres() {
    let sb = StdSandbox::new("geo-bounds");

    // Valid global extremes: Equator, Poles, Antimeridian, Southern & Western Hemispheres
    for (city, lat, lon, tz) in [
        ("Null Island", "0", "0", "UTC"),
        ("North Pole", "90", "0", "UTC"),
        ("South Pole", "-90", "0", "Antarctica/South_Pole"),
        ("Antimeridian East", "-16.5", "180", "Pacific/Fiji"),
        ("Antimeridian West", "-16.5", "-180", "Pacific/Fiji"),
        ("Sydney", "-33.8688", "151.2093", "Australia/Sydney"),
        (
            "Buenos Aires",
            "-34.6037",
            "-58.3816",
            "America/Argentina/Buenos_Aires",
        ),
        ("Reykjavik", "64.1466", "-21.9426", "Atlantic/Reykjavik"),
    ] {
        let out = sb.run(&[
            "set-config",
            "--city",
            city,
            "--lat",
            lat,
            "--lon",
            lon,
            "--tz",
            tz,
        ]);
        assert!(
            out.status.success(),
            "valid coords ({city}: {lat}, {lon}) failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let check = sb.run(&["check-config"]);
        assert!(check.status.success(), "check-config failed for {city}");
    }

    // Out-of-range coordinates rejected
    for (flag, bad) in [
        ("--lat", "90.0001"),
        ("--lat", "-90.0001"),
        ("--lon", "180.0001"),
        ("--lon", "-180.0001"),
        ("--lat", "NaN"),
        ("--lon", "-inf"),
    ] {
        assert!(!sb.run(&["set-config", flag, bad]).status.success());
    }
}

#[test]
fn concurrent_atomic_writes_leave_valid_0600_json_and_zero_temp_files() {
    let sb = StdSandbox::new("concurrent-atomic");
    let cfg_home = sb.config_home.clone();
    let cache_home = sb.cache_home.clone();
    let home = sb.home.clone();

    let handles: Vec<_> = (0..16)
        .map(|i| {
            let cfg_home = cfg_home.clone();
            let cache_home = cache_home.clone();
            let home = home.clone();
            thread::spawn(move || {
                Command::new(env!("CARGO_BIN_EXE_weatherctl"))
                    .args([
                        "set-config",
                        "--city",
                        &format!("Worker-{i}"),
                        "--lat",
                        &format!("{:.2}", (i as f64) * 5.0 - 40.0),
                        "--lon",
                        &format!("{:.2}", (i as f64) * 10.0 - 80.0),
                    ])
                    .env("HOME", &home)
                    .env("XDG_CONFIG_HOME", &cfg_home)
                    .env("XDG_CACHE_HOME", &cache_home)
                    .output()
                    .unwrap()
            })
        })
        .collect();

    for h in handles {
        let out = h.join().unwrap();
        assert!(
            out.status.success(),
            "worker failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let cfg_dir = sb.config_home.join("simple-weather-rs");
    let cfg_file = cfg_dir.join("config.json");
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cfg_file).unwrap()).unwrap();
    assert!(parsed["city"].as_str().unwrap().starts_with("Worker-"));

    // No leftover .tmp.* files after atomic renames
    let entries: Vec<_> = fs::read_dir(&cfg_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        entries,
        vec!["config.json"],
        "unexpected leftover temp files: {entries:?}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&cfg_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&cfg_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}

#[test]
fn non_systemd_distro_gracefully_warns_without_failing_set_config() {
    let sb = StdSandbox::new("non-systemd");
    let timer_dir = sb.config_home.join("systemd/user");
    fs::create_dir_all(&timer_dir).unwrap();
    fs::write(
        timer_dir.join("simple-weather-rs.timer"),
        "[Timer]\nOnUnitActiveSec=15min\n",
    )
    .unwrap();

    let out = sb
        .cmd(&["set-config", "--refresh-minutes", "25"])
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "set-config must succeed even when systemctl is absent: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cfg: serde_json::Value = serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
    assert_eq!(cfg["refresh_minutes"], 25);
}

#[test]
fn saved_locations_lifecycle_dedup_cap_and_cache_sync() {
    let sb = StdSandbox::new("saved-locations");

    // Seed a minimal valid weather.json cache so bookmark mutations verify cache sync
    let cache_dir = sb.cache_home.join("simple-weather-rs");
    fs::create_dir_all(&cache_dir).unwrap();
    let cache_file = cache_dir.join("weather.json");
    let seed_snap = serde_json::json!({
        "schema_version": 2,
        "provider": "open-meteo",
        "provider_label": "Open-Meteo",
        "city": "北京",
        "city_zh": "北京",
        "city_en": "Beijing",
        "latitude": 39.9042,
        "longitude": 116.4074,
        "timezone": "Asia/Shanghai",
        "observed_at": "2026-12-06T12:00",
        "fetched_at_unix": 1796529600,
        "current": {
            "temp_c": 18.0,
            "feels_like_c": 17.5,
            "humidity_percent": 55,
            "dew_point_c": 9.0,
            "wind_speed_kmh": 8.0,
            "wind_gusts_kmh": 14.0,
            "wind_dir_deg": 90,
            "pressure_hpa": 1015.0,
            "visibility_km": 15.0,
            "cloud_cover_percent": 20,
            "uv_index": 3.0,
            "precipitation_mm": 0.0,
            "precip_prob_percent": 10,
            "weather_code": 1,
            "condition_text": "晴间少云",
            "icon_name": "weather-few-clouds-symbolic",
            "is_night": false
        },
        "hourly": [],
        "daily": []
    });
    fs::write(
        &cache_file,
        serde_json::to_string_pretty(&seed_snap).unwrap(),
    )
    .unwrap();

    // 1. Initially empty
    let list0: serde_json::Value =
        serde_json::from_slice(&sb.run(&["locations", "list", "--json"]).stdout).unwrap();
    assert_eq!(list0["locations"].as_array().unwrap().len(), 0);
    assert!(list0["active_index"].is_null());

    // 2. Save current default location (Beijing)
    assert!(sb.run(&["locations", "save-current"]).status.success());

    // 3. Add Tokyo & verify coordinate-dedup upsert within 0.01°
    assert!(sb
        .run(&[
            "locations",
            "add",
            "--city",
            "Tokyo",
            "--city-zh",
            "东京",
            "--city-en",
            "Tokyo",
            "--lat",
            "35.6762",
            "--lon",
            "139.6503",
            "--tz",
            "Asia/Tokyo",
        ])
        .status
        .success());
    assert!(sb
        .run(&[
            "locations",
            "add",
            "--city",
            "Tokyo Central",
            "--city-zh",
            "东京都",
            "--city-en",
            "Tokyo",
            "--lat",
            "35.6800",
            "--lon",
            "139.6550",
            "--tz",
            "Asia/Tokyo",
        ])
        .status
        .success());

    let list1: serde_json::Value =
        serde_json::from_slice(&sb.run(&["locations", "list", "--json"]).stdout).unwrap();
    assert_eq!(
        list1["locations"].as_array().unwrap().len(),
        2,
        "coord dedup must update in place"
    );
    assert_eq!(list1["active_index"], 0);
    assert_eq!(list1["locations"][1]["city"], "Tokyo Central");

    // 4. Select index 1 (without --fetch so offline) and verify weather.json synced
    assert!(sb.run(&["locations", "select", "1"]).status.success());
    let cached: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cache_file).unwrap()).unwrap();
    assert_eq!(cached["saved_locations"].as_array().unwrap().len(), 2);
    assert_eq!(cached["active_location_index"], 1);

    // 5. Remove index 0 -> active shifts to 0
    assert!(sb.run(&["locations", "remove", "0"]).status.success());
    let list2: serde_json::Value =
        serde_json::from_slice(&sb.run(&["locations", "list", "--json"]).stdout).unwrap();
    assert_eq!(list2["locations"].as_array().unwrap().len(), 1);
    assert_eq!(list2["active_index"], 0);

    // 6. Out-of-bounds indices rejected
    assert!(!sb.run(&["locations", "select", "99"]).status.success());
    assert!(!sb.run(&["locations", "remove", "99"]).status.success());

    // 7. Fill up to 12 distinct locations -> 13th rejected
    for i in 1..12 {
        let city = format!("City-{i}");
        let lat = format!("{:.2}", -50.0 + (i as f64) * 8.0);
        let lon = format!("{:.2}", -100.0 + (i as f64) * 15.0);
        assert!(
            sb.run(&[
                "locations",
                "add",
                "--city",
                &city,
                "--lat",
                &lat,
                "--lon",
                &lon
            ])
            .status
            .success(),
            "adding city #{i} up to cap 12 must succeed"
        );
    }
    let overflow = sb.run(&[
        "locations",
        "add",
        "--city",
        "Overflow-13",
        "--lat",
        "60.0",
        "--lon",
        "25.0",
    ]);
    assert!(
        !overflow.status.success(),
        "13th saved location must be rejected"
    );
}

#[test]
fn weather_alerts_config_persistence_and_rule_evaluation() {
    let sb = StdSandbox::new("alerts-eval");

    // 1. Alert settings persistence & clamping
    assert!(sb
        .run(&["set-config", "--alerts", "off", "--alert-cooldown", "1"])
        .status
        .success());
    let cfg1: serde_json::Value = serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
    assert_eq!(cfg1["alerts"]["enabled"], false);
    assert_eq!(
        cfg1["alerts"]["cooldown_minutes"], 15,
        "cooldown below 15 must clamp to 15"
    );

    assert!(sb
        .run(&["set-config", "--alerts", "on", "--alert-cooldown", "9999"])
        .status
        .success());
    let cfg2: serde_json::Value = serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
    assert_eq!(cfg2["alerts"]["enabled"], true);
    assert_eq!(
        cfg2["alerts"]["cooldown_minutes"], 1440,
        "cooldown above 1440 must clamp to 1440"
    );

    assert!(
        !sb.run(&["set-config", "--alerts", "maybe"])
            .status
            .success(),
        "invalid --alerts value must be rejected"
    );

    // 2. --force-test works offline without sending DBus notification
    for lang in ["zh", "en"] {
        let out = sb.run(&["check-alerts", "--force-test", "--json", "--lang", lang]);
        assert!(out.status.success());
        let arr: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(arr.as_array().unwrap().len(), 1);
        assert_eq!(arr[0]["category"], "test");
    }

    // 3. Evaluate synthetic caches: calm vs severe+wind+air+temp_drop vs incoming rain
    let cache_dir = sb.cache_home.join("simple-weather-rs");
    fs::create_dir_all(&cache_dir).unwrap();
    let cache_file = cache_dir.join("weather.json");

    let write_snap = |code: i32, temp: f64, gust: f64, aqi: u16, hourly: serde_json::Value| {
        let snap = serde_json::json!({
            "schema_version": 2,
            "provider": "open-meteo",
            "provider_label": "Open-Meteo",
            "city": "北京",
            "city_zh": "北京",
            "city_en": "Beijing",
            "latitude": 39.9042,
            "longitude": 116.4074,
            "timezone": "Asia/Shanghai",
            "observed_at": "2026-12-06T12:00",
            "fetched_at_unix": 1796529600,
            "current": {
                "temp_c": temp,
                "feels_like_c": temp,
                "humidity_percent": 60,
                "dew_point_c": 10.0,
                "wind_speed_kmh": 15.0,
                "wind_gusts_kmh": gust,
                "wind_dir_deg": 180,
                "pressure_hpa": 1012.0,
                "visibility_km": 10.0,
                "cloud_cover_percent": 30,
                "uv_index": 2.0,
                "precipitation_mm": 0.0,
                "precip_prob_percent": 10,
                "weather_code": code,
                "condition_text": "晴",
                "icon_name": "weather-clear-symbolic",
                "is_night": false,
                "air_quality": { "aqi": aqi, "pm2_5": 95.0 }
            },
            "hourly": hourly,
            "daily": []
        });
        fs::write(&cache_file, serde_json::to_string_pretty(&snap).unwrap()).unwrap();
    };

    // Calm -> 0 alerts
    let mk_hr = |label: &str, temp: f64, prob: u8, icon: &str| {
        serde_json::json!({
            "time_iso": format!("2026-12-06T{label}"),
            "label": label,
            "temp_c": temp,
            "precip_prob_percent": prob,
            "is_night": false,
            "condition_text": "晴",
            "icon_name": icon
        })
    };

    write_snap(
        0,
        22.0,
        15.0,
        45,
        serde_json::json!([
            mk_hr("12:00", 22.0, 10, "weather-clear-symbolic"),
            mk_hr("13:00", 22.0, 10, "weather-clear-symbolic"),
            mk_hr("14:00", 21.0, 15, "weather-clear-symbolic")
        ]),
    );
    let calm_out = sb.run(&["check-alerts", "--json", "--lang", "en"]);
    assert!(
        calm_out.status.success(),
        "{}",
        String::from_utf8_lossy(&calm_out.stderr)
    );
    let calm: serde_json::Value = serde_json::from_slice(&calm_out.stdout).unwrap();
    assert_eq!(calm.as_array().unwrap().len(), 0);

    // Storm + strong gust + poor AQI + sharp temp drop -> 4 alerts
    write_snap(
        95,
        24.0,
        58.0,
        185,
        serde_json::json!([
            mk_hr("12:00", 24.0, 90, "weather-storm-symbolic"),
            mk_hr("13:00", 21.0, 90, "weather-storm-symbolic"),
            mk_hr("14:00", 14.0, 85, "weather-storm-symbolic")
        ]),
    );
    let stormy_out = sb.run(&["check-alerts", "--json", "--lang", "en"]);
    assert!(
        stormy_out.status.success(),
        "{}",
        String::from_utf8_lossy(&stormy_out.stderr)
    );
    let stormy: serde_json::Value = serde_json::from_slice(&stormy_out.stdout).unwrap();
    let cats: Vec<&str> = stormy
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["category"].as_str().unwrap())
        .collect();
    assert!(cats.contains(&"severe"), "missing severe alert: {cats:?}");
    assert!(cats.contains(&"wind"), "missing wind alert: {cats:?}");
    assert!(cats.contains(&"air"), "missing air alert: {cats:?}");
    assert!(
        cats.contains(&"temp_drop"),
        "missing temp_drop alert: {cats:?}"
    );

    // Incoming rain while currently dry -> rain alert
    write_snap(
        1,
        20.0,
        12.0,
        50,
        serde_json::json!([
            mk_hr("12:00", 20.0, 15, "weather-few-clouds-symbolic"),
            mk_hr("13:00", 19.0, 20, "weather-few-clouds-symbolic"),
            mk_hr("14:00", 18.0, 85, "weather-showers-symbolic")
        ]),
    );
    let rain_out = sb.run(&["check-alerts", "--json", "--lang", "zh"]);
    assert!(
        rain_out.status.success(),
        "{}",
        String::from_utf8_lossy(&rain_out.stderr)
    );
    let rain: serde_json::Value = serde_json::from_slice(&rain_out.stdout).unwrap();
    assert_eq!(rain.as_array().unwrap().len(), 1);
    assert_eq!(rain[0]["category"], "rain");

    // Disabled alerts -> 0 alerts even on incoming rain
    assert!(sb.run(&["set-config", "--alerts", "off"]).status.success());
    let dis_out = sb.run(&["check-alerts", "--json"]);
    assert!(
        dis_out.status.success(),
        "{}",
        String::from_utf8_lossy(&dis_out.stderr)
    );
    let disabled: serde_json::Value = serde_json::from_slice(&dis_out.stdout).unwrap();
    assert_eq!(disabled.as_array().unwrap().len(), 0);

    // Re-enable alerts and verify official_warnings inside weather.json evaluate cleanly
    assert!(sb.run(&["set-config", "--alerts", "on"]).status.success());
    let official_snap = serde_json::json!({
        "schema_version": 2,
        "provider": "open-meteo",
        "provider_label": "Open-Meteo",
        "city": "北京",
        "city_zh": "北京",
        "city_en": "Beijing",
        "latitude": 39.9042,
        "longitude": 116.4074,
        "observed_at": "2026-12-07T11:30",
        "fetched_at_unix": 1796614200,
        "current": {
            "temp_c": 18.0,
            "feels_like_c": 18.0,
            "humidity_percent": 60,
            "wind_speed_kmh": 10.0,
            "wind_gusts_kmh": 12.0,
            "wind_dir_deg": 180,
            "pressure_hpa": 1015.0,
            "precipitation_mm": 0.0,
            "cloud_cover_percent": 20,
            "uv_index": 2.0,
            "is_night": false,
            "condition_text": "多云",
            "icon_name": "weather-few-clouds-symbolic"
        },
        "hourly": [],
        "daily": [],
        "official_warnings": [{
            "id": "110100_20261207_red",
            "headline": "北京市气象台发布暴雨红色预警信号",
            "event": "暴雨红色预警信号",
            "severity": "extreme",
            "level_color": "red",
            "sender": "北京市气象台",
            "issued_at": "2026/12/07 11:30",
            "description": "3小时内降雨量将达100毫米以上。",
            "source": "NMC China"
        }]
    });
    fs::write(
        &cache_file,
        serde_json::to_string_pretty(&official_snap).unwrap(),
    )
    .unwrap();
    let off_out = sb.run(&["check-alerts", "--json", "--lang", "zh"]);
    assert!(
        off_out.status.success(),
        "{}",
        String::from_utf8_lossy(&off_out.stderr)
    );
    let off_arr: serde_json::Value = serde_json::from_slice(&off_out.stdout).unwrap();
    assert_eq!(off_arr.as_array().unwrap().len(), 1);
    assert_eq!(off_arr[0]["category"], "official");
    assert_eq!(off_arr[0]["critical"], true);
}
