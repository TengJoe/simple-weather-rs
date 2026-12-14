use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempSandbox {
    root: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
}

impl TempSandbox {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "simple-weather-rs-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let config_home = root.join("config");
        let cache_home = root.join("cache");
        fs::create_dir_all(&config_home).unwrap();
        fs::create_dir_all(&cache_home).unwrap();
        Self {
            root,
            config_home,
            cache_home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_weatherctl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .output()
            .expect("failed to execute weatherctl")
    }
}

impl Drop for TempSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn sample_legacy_cache_json(fetched_at_unix: i64) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "fetched_at_unix": {fetched_at_unix},
  "observed_at": "2026-12-03T21:00",
  "provider": "open-meteo",
  "provider_label": "Open-Meteo",
  "city": "测试城",
  "latitude": 39.9042,
  "longitude": 116.4074,
  "current": {{
    "temp_c": 18.5,
    "feels_like_c": 18.0,
    "humidity_percent": 72,
    "wind_speed_kmh": 8.0,
    "wind_dir_deg": 90,
    "pressure_hpa": 1018.0,
    "precipitation_mm": 0.0,
    "precip_prob_percent": 15,
    "cloud_cover_percent": 40,
    "uv_index": 3.2,
    "is_night": false,
    "condition_text": "多云",
    "icon_name": "weather-few-clouds-symbolic"
  }},
  "hourly": [],
  "daily": []
}}"#
    )
}

#[test]
fn help_and_initial_config_work() {
    let sb = TempSandbox::new("init");
    let help = sb.run(&["--help"]);
    assert!(help.status.success());
    let help_out = String::from_utf8_lossy(&help.stdout);
    assert!(help_out.contains("weatherctl"));
    assert!(help_out.contains("auto-locate"));

    // --version / -V must report the crate version (issue reports ask for it).
    for flag in ["--version", "-V"] {
        let ver = sb.run(&[flag]);
        assert!(ver.status.success(), "{flag} must exit 0");
        assert_eq!(
            String::from_utf8_lossy(&ver.stdout).trim(),
            format!("weatherctl {}", env!("CARGO_PKG_VERSION"))
        );
    }

    let check = sb.run(&["check-config"]);
    assert!(check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains("北京"));

    let get_cfg = sb.run(&["get-config"]);
    assert!(get_cfg.status.success());
    let cfg_json: serde_json::Value =
        serde_json::from_slice(&get_cfg.stdout).expect("valid config JSON");
    assert_eq!(cfg_json["city"], "北京");
    assert_eq!(cfg_json["provider"], "open-meteo");
    assert_eq!(cfg_json["refresh_minutes"], 15);
}

#[test]
fn set_config_updates_fields_and_clamps_refresh_minutes() {
    let sb = TempSandbox::new("set-config");
    let out = sb.run(&[
        "set-config",
        "--city",
        "海淀区",
        "--lat",
        "39.9593",
        "--lon",
        "116.2980",
        "--tz",
        "Asia/Shanghai",
        "--provider",
        "qweather",
        "--model",
        "ecmwf_ifs025",
        "--qweather-host",
        "test.qweatherapi.com",
        "--qweather-key",
        "dummy-key",
        "--refresh-minutes",
        "2",
    ]);
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let get_cfg = sb.run(&["get-config"]);
    assert!(get_cfg.status.success());
    let cfg: serde_json::Value = serde_json::from_slice(&get_cfg.stdout).unwrap();
    // Changing --city without --city-zh/--city-en clears default/previous bilingual fields cleanly
    assert_eq!(cfg["city"], "海淀区");
    assert!(cfg["city_en"].is_null());
    assert!(cfg["city_zh"].is_null());
    assert_eq!(cfg["provider"], "qweather");
    assert_eq!(cfg["open_meteo_model"], "ecmwf_ifs025");
    assert_eq!(cfg["qweather"]["host"], "test.qweatherapi.com");
    assert_eq!(cfg["qweather"]["api_key"], "dummy-key");
    // Clamped to minimum 5 minutes
    assert_eq!(cfg["refresh_minutes"], 5);

    let out_bi = sb.run(&[
        "set-config",
        "--city",
        "New York",
        "--city-zh",
        "纽约市",
        "--city-en",
        "New York",
    ]);
    assert!(out_bi.status.success());
    let cfg_bi: serde_json::Value =
        serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
    assert_eq!(cfg_bi["city"], "New York");
    assert_eq!(cfg_bi["city_zh"], "纽约市");
    assert_eq!(cfg_bi["city_en"], "New York");

    let bad_lang = sb.run(&["search-city", "Paris", "--lang", "fr"]);
    assert!(!bad_lang.status.success());
}

#[test]
fn qweather_without_key_fails_cleanly() {
    let sb = TempSandbox::new("qw-nokey");
    let set_out = sb.run(&["set-config", "--provider", "qweather"]);
    assert!(set_out.status.success());

    let fetch_out = sb.run(&["fetch", "--force"]);
    assert!(!fetch_out.status.success());
    let err = String::from_utf8_lossy(&fetch_out.stderr);
    assert!(err.contains("API key"), "unexpected stderr: {err}");
}

#[test]
fn status_and_fetch_respect_cache_and_legacy_schema() {
    let sb = TempSandbox::new("cache");
    // Missing cache fails cleanly
    let miss = sb.run(&["status"]);
    assert!(!miss.status.success());

    // Write legacy v1 cache without newer optional fields
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let cache_dir = sb.cache_home.join("simple-weather-rs");
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(
        cache_dir.join("weather.json"),
        sample_legacy_cache_json(now),
    )
    .unwrap();

    let st = sb.run(&["status"]);
    assert!(st.status.success());
    let st_out = String::from_utf8_lossy(&st.stdout);
    assert!(st_out.contains("测试城"), "stdout={st_out}");
    assert!(st_out.contains("18.5°C"), "stdout={st_out}");

    let cfg_match = sb.run(&[
        "set-config",
        "--city",
        "测试城",
        "--lat",
        "39.9042",
        "--lon",
        "116.4074",
    ]);
    assert!(cfg_match.status.success());

    // Non-forced fetch hits fresh cache offline without network when config matches
    let hit = sb.run(&["fetch", "--max-age-secs", "3600", "--json"]);
    assert!(hit.status.success());
    let snap: serde_json::Value = serde_json::from_slice(&hit.stdout).unwrap();
    assert_eq!(snap["city"], "测试城");
    assert_eq!(snap["current"]["wind_gusts_kmh"], 0.0);
}

#[test]
fn empty_city_search_and_unknown_subcommand_behave_cleanly() {
    let sb = TempSandbox::new("misc");
    let empty_geo = sb.run(&["search-city", "", "--json"]);
    assert!(empty_geo.status.success());
    assert_eq!(String::from_utf8_lossy(&empty_geo.stdout).trim(), "[]");

    let bad_cmd = sb.run(&["no-such-cmd"]);
    assert!(!bad_cmd.status.success());

    let bad_locate = sb.run(&["auto-locate", "--unknown-flag"]);
    assert!(!bad_locate.status.success());

    for bad_args in [
        &["set-config", "--lat", "NaN"][..],
        &["set-config", "--lat", "91.5"][..],
        &["set-config", "--lon", "inf"][..],
        &["set-config", "--lon", "-181"][..],
        &["set-config", "--city", ""][..],
        &["set-config", "--tz", ""][..],
        &["set-config", "--qweather-host", "bad\\host"][..],
        &["fetch", "--max-age-secs", "-5"][..],
        &["status", "--unknown"][..],
        &["doctor", "--unknown"][..],
    ] {
        let res = sb.run(bad_args);
        assert!(!res.status.success(), "expected failure for {bad_args:?}");
    }

    // --qweather-key-stdin reads key cleanly from stdin without exposing it in argv
    {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_weatherctl"))
            .args(["set-config", "--qweather-key-stdin"])
            .env("XDG_CONFIG_HOME", &sb.config_home)
            .env("XDG_CACHE_HOME", &sb.cache_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"secret-stdin-key\n")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let cfg: serde_json::Value =
            serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
        assert_eq!(cfg["qweather"]["api_key"], "secret-stdin-key");

        // Oversized (>4096 bytes) stdin key must be rejected cleanly without corrupting config.json
        let mut big = Command::new(env!("CARGO_BIN_EXE_weatherctl"))
            .args(["set-config", "--qweather-key-stdin"])
            .env("XDG_CONFIG_HOME", &sb.config_home)
            .env("XDG_CACHE_HOME", &sb.cache_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = big.stdin.as_mut().unwrap().write_all(&vec![b'A'; 8192]);
        drop(big.stdin.take());
        let big_out = big.wait_with_output().unwrap();
        assert!(
            !big_out.status.success(),
            "oversized --qweather-key-stdin must fail"
        );
        let cfg_after: serde_json::Value =
            serde_json::from_slice(&sb.run(&["get-config"]).stdout).unwrap();
        assert_eq!(cfg_after["qweather"]["api_key"], "secret-stdin-key");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ok_cfg = sb.run(&["set-config", "--city", "测试市"]);
        assert!(ok_cfg.status.success());
        let mode = fs::metadata(sb.config_home.join("simple-weather-rs/config.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "config.json must be mode 0600, got {:o}", mode);
    }

    let doc = sb.run(&["doctor", "--json"]);
    assert!(doc.status.success());
    let doc_json: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_json["city"], "测试市");
    assert_eq!(doc_json["cache_present"], false);
}

#[test]
fn corrupted_cache_and_subzero_v2_snapshot_behave_cleanly() {
    let sb = TempSandbox::new("corrupt-and-v2");
    let cache_dir = sb.cache_home.join("simple-weather-rs");
    fs::create_dir_all(&cache_dir).unwrap();
    let cache_file = cache_dir.join("weather.json");

    // Corrupted JSON cache fails gracefully on both `status` and `status --json`, and `doctor` stays healthy
    fs::write(&cache_file, "{not-valid-json").unwrap();
    let bad_st = sb.run(&["status"]);
    assert!(!bad_st.status.success());
    let bad_st_json = sb.run(&["status", "--json"]);
    assert!(!bad_st_json.status.success());
    let doc = sb.run(&["doctor", "--json"]);
    assert!(doc.status.success());
    let doc_json: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_json["cache_present"], false);

    // Schema v2 extreme sub-zero & hazardous AQI cache round-trips offline
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let v2 = format!(
        r#"{{
  "schema_version": 2,
  "fetched_at_unix": {now},
  "observed_at": "2026-01-20T04:00",
  "provider": "open-meteo",
  "provider_label": "Open-Meteo",
  "city": "漠河市",
  "latitude": 52.97,
  "longitude": 122.53,
  "current": {{
    "temp_c": -38.6,
    "feels_like_c": -45.2,
    "humidity_percent": 78,
    "wind_speed_kmh": 14.5,
    "wind_gusts_kmh": 28.0,
    "wind_dir_deg": 330,
    "pressure_hpa": 1034.0,
    "precipitation_mm": 0.4,
    "precip_prob_percent": 60,
    "cloud_cover_percent": 90,
    "uv_index": 0.0,
    "dew_point_c": -41.0,
    "visibility_km": 1.2,
    "sunrise": "08:12",
    "sunset": "16:18",
    "is_night": true,
    "condition_text": "雪",
    "icon_name": "weather-snow-symbolic",
    "weather_code": 75,
    "air_quality": {{ "aqi": 420, "pm2_5": 380.0, "pm10": 450.0 }}
  }},
  "hourly": [],
  "daily": []
}}"#
    );
    fs::write(&cache_file, v2).unwrap();
    let ok_st = sb.run(&["status"]);
    assert!(ok_st.status.success());
    let out = String::from_utf8_lossy(&ok_st.stdout);
    assert!(
        out.contains("漠河市") && out.contains("-38.6°C"),
        "out={out}"
    );

    let cfg_match = sb.run(&[
        "set-config",
        "--city",
        "漠河市",
        "--lat",
        "52.97",
        "--lon",
        "122.53",
    ]);
    assert!(cfg_match.status.success());

    let hit = sb.run(&["fetch", "--max-age-secs", "3600", "--json"]);
    assert!(hit.status.success());
    let snap: serde_json::Value = serde_json::from_slice(&hit.stdout).unwrap();
    assert_eq!(snap["current"]["air_quality"]["aqi"], 420);
    assert_eq!(snap["current"]["weather_code"], 75);

    // Waybar format works offline in both zh and en, and rejects unknown formats
    let wb_zh = sb.run(&["status", "--format", "waybar", "--lang", "zh"]);
    assert!(wb_zh.status.success());
    let wb_zh_json: serde_json::Value = serde_json::from_slice(&wb_zh.stdout).unwrap();
    assert_eq!(wb_zh_json["alt"], "snow");
    assert!(wb_zh_json["text"].as_str().unwrap().contains("-39°"));
    assert!(wb_zh_json["tooltip"].as_str().unwrap().contains("AQI 420"));

    let wb_en = sb.run(&["status", "--format", "waybar", "--lang", "en"]);
    assert!(wb_en.status.success());
    let wb_en_json: serde_json::Value = serde_json::from_slice(&wb_en.stdout).unwrap();
    assert!(wb_en_json["tooltip"]
        .as_str()
        .unwrap()
        .contains("Source: Open-Meteo"));

    let bad_fmt = sb.run(&["status", "--format", "bogus"]);
    assert!(!bad_fmt.status.success());
}
