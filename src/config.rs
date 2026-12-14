use crate::model::{ProviderKind, SavedLocationBrief};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_SAVED_LOCATIONS: usize = 12;
pub const DEFAULT_QWEATHER_MONTHLY_LIMIT: u32 = 40_000;

fn default_qweather_monthly_limit() -> u32 {
    DEFAULT_QWEATHER_MONTHLY_LIMIT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AlertConfig {
    pub enabled: bool,
    pub cooldown_minutes: u64,
    pub rain_prob_threshold: u8,
    pub gust_kmh_threshold: f64,
    pub aqi_threshold: u16,
    pub temp_drop_c_threshold: f64,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cooldown_minutes: 180,
            rain_prob_threshold: 70,
            gust_kmh_threshold: 45.0,
            aqi_threshold: 150,
            temp_drop_c_threshold: 8.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub city: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_en: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
    pub provider: ProviderKind,
    pub open_meteo_model: String,
    pub refresh_minutes: u64,
    pub qweather: QWeatherConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_locations: Vec<SavedLocationBrief>,
    #[serde(default)]
    pub alerts: AlertConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QWeatherConfig {
    pub host: String,
    pub api_key: String,
    #[serde(default = "default_qweather_monthly_limit")]
    pub monthly_limit: u32,
}

impl Default for QWeatherConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            api_key: String::new(),
            monthly_limit: DEFAULT_QWEATHER_MONTHLY_LIMIT,
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            city: "北京".to_string(),
            city_zh: Some("北京".to_string()),
            city_en: Some("Beijing".to_string()),
            latitude: 39.9042,
            longitude: 116.4074,
            timezone: "Asia/Shanghai".to_string(),
            provider: ProviderKind::OpenMeteo,
            open_meteo_model: "best_match".to_string(),
            refresh_minutes: 15,
            qweather: QWeatherConfig::default(),
            saved_locations: Vec::new(),
            alerts: AlertConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn current_location(&self) -> SavedLocationBrief {
        SavedLocationBrief {
            city: self.city.clone(),
            city_zh: self.city_zh.clone(),
            city_en: self.city_en.clone(),
            latitude: self.latitude,
            longitude: self.longitude,
            timezone: self.timezone.clone(),
        }
    }

    pub fn active_location_index(&self) -> Option<usize> {
        self.saved_locations
            .iter()
            .position(|loc| {
                (loc.latitude - self.latitude).abs() <= 1e-2
                    && (loc.longitude - self.longitude).abs() <= 1e-2
                    && loc.city == self.city
            })
            .or_else(|| {
                self.saved_locations.iter().position(|loc| {
                    (loc.latitude - self.latitude).abs() <= 1e-2
                        && (loc.longitude - self.longitude).abs() <= 1e-2
                })
            })
    }

    pub fn upsert_saved_location(&mut self, loc: SavedLocationBrief) -> Result<usize, String> {
        if loc.city.trim().is_empty() {
            return Err("location city must not be empty".to_string());
        }
        if !loc.latitude.is_finite() || !(-90.0..=90.0).contains(&loc.latitude) {
            return Err("location latitude out of range [-90, 90]".to_string());
        }
        if !loc.longitude.is_finite() || !(-180.0..=180.0).contains(&loc.longitude) {
            return Err("location longitude out of range [-180, 180]".to_string());
        }
        if let Some(idx) = self.saved_locations.iter().position(|existing| {
            (existing.latitude - loc.latitude).abs() <= 1e-2
                && (existing.longitude - loc.longitude).abs() <= 1e-2
        }) {
            self.saved_locations[idx] = loc;
            return Ok(idx);
        }
        if self.saved_locations.len() >= MAX_SAVED_LOCATIONS {
            return Err(format!(
                "saved locations limit reached (max {MAX_SAVED_LOCATIONS})"
            ));
        }
        self.saved_locations.push(loc);
        Ok(self.saved_locations.len() - 1)
    }

    pub fn remove_saved_location(&mut self, idx: usize) -> Result<SavedLocationBrief, String> {
        if idx >= self.saved_locations.len() {
            return Err(format!(
                "location index {idx} out of bounds (have {})",
                self.saved_locations.len()
            ));
        }
        Ok(self.saved_locations.remove(idx))
    }

    pub fn select_saved_location(&mut self, idx: usize) -> Result<SavedLocationBrief, String> {
        let loc = self.saved_locations.get(idx).cloned().ok_or_else(|| {
            format!(
                "location index {idx} out of bounds (have {})",
                self.saved_locations.len()
            )
        })?;
        self.city = loc.city.clone();
        self.city_zh = loc.city_zh.clone();
        self.city_en = loc.city_en.clone();
        self.latitude = loc.latitude;
        self.longitude = loc.longitude;
        self.timezone = loc.timezone.clone();
        Ok(loc)
    }
}

pub fn default_alert_state_path() -> Result<PathBuf, String> {
    Ok(cache_root_dir()?
        .join("simple-weather-rs")
        .join("alert_state.json"))
}

pub fn default_qweather_quota_path() -> Result<PathBuf, String> {
    Ok(cache_root_dir()?
        .join("simple-weather-rs")
        .join("qweather_quota.json"))
}

fn env_abs_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn config_root_dir() -> Result<PathBuf, String> {
    if let Some(xdg) = env_abs_path("XDG_CONFIG_HOME") {
        return Ok(xdg);
    }
    #[cfg(target_os = "macos")]
    {
        let home = env_abs_path("HOME")
            .ok_or_else(|| "neither absolute XDG_CONFIG_HOME nor HOME is set".to_string())?;
        return Ok(home.join("Library").join("Application Support"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env_abs_path("APPDATA") {
            return Ok(appdata);
        }
        let home = env_abs_path("USERPROFILE")
            .or_else(|| env_abs_path("HOME"))
            .ok_or_else(|| {
                "neither absolute XDG_CONFIG_HOME, APPDATA, nor USERPROFILE is set".to_string()
            })?;
        return Ok(home.join(".config"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let home = env_abs_path("HOME")
            .ok_or_else(|| "neither absolute XDG_CONFIG_HOME nor HOME is set".to_string())?;
        Ok(home.join(".config"))
    }
}

fn cache_root_dir() -> Result<PathBuf, String> {
    if let Some(xdg) = env_abs_path("XDG_CACHE_HOME") {
        return Ok(xdg);
    }
    #[cfg(target_os = "macos")]
    {
        let home = env_abs_path("HOME")
            .ok_or_else(|| "neither absolute XDG_CACHE_HOME nor HOME is set".to_string())?;
        return Ok(home.join("Library").join("Caches"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = env_abs_path("LOCALAPPDATA").or_else(|| env_abs_path("APPDATA")) {
            return Ok(local);
        }
        let home = env_abs_path("USERPROFILE")
            .or_else(|| env_abs_path("HOME"))
            .ok_or_else(|| {
                "neither absolute XDG_CACHE_HOME, LOCALAPPDATA, nor USERPROFILE is set".to_string()
            })?;
        return Ok(home.join(".cache"));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let home = env_abs_path("HOME")
            .ok_or_else(|| "neither absolute XDG_CACHE_HOME nor HOME is set".to_string())?;
        Ok(home.join(".cache"))
    }
}

pub fn default_config_path() -> Result<PathBuf, String> {
    Ok(config_root_dir()?
        .join("simple-weather-rs")
        .join("config.json"))
}

pub fn default_cache_path() -> Result<PathBuf, String> {
    Ok(cache_root_dir()?
        .join("simple-weather-rs")
        .join("weather.json"))
}

pub fn load_or_init_config(path: &Path) -> Result<AppConfig, String> {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<AppConfig>(&raw)
            .map_err(|e| format!("invalid config JSON {}: {e}", path.display())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let cfg = AppConfig::default();
            let content = serde_json::to_string_pretty(&cfg)
                .map_err(|e| format!("failed to serialize default config: {e}"))?;
            match atomic_create_if_absent(path, format!("{content}\n").as_bytes(), Some(0o600)) {
                Ok(true) => Ok(cfg),
                Ok(false) => {
                    let raw = fs::read_to_string(path)
                        .map_err(|re| format!("failed to read config {}: {re}", path.display()))?;
                    serde_json::from_str::<AppConfig>(&raw)
                        .map_err(|pe| format!("invalid config JSON {}: {pe}", path.display()))
                }
                Err(e) => Err(format!("failed to write default config: {e}")),
            }
        }
        Err(err) => Err(format!("failed to read config {}: {err}", path.display())),
    }
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> io::Result<()> {
    let content = serde_json::to_string_pretty(cfg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    atomic_write_with_mode(path, format!("{content}\n").as_bytes(), Some(0o600))
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with_mode(path, bytes, None)
}

fn create_dir_with_mode(dir: &Path, unix_mode: Option<u32>) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(mode) = unix_mode {
        use std::os::unix::fs::DirBuilderExt;
        return fs::DirBuilder::new().recursive(true).mode(mode).create(dir);
    }
    #[cfg(not(unix))]
    let _ = unix_mode;
    fs::create_dir_all(dir)
}

fn write_new_exclusive(path: &Path, bytes: &[u8], unix_mode: Option<u32>) -> io::Result<()> {
    use std::io::Write;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if let Some(mode) = unix_mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = unix_mode;
    let mut file = opts.open(path)?;
    #[cfg(unix)]
    if let Some(mode) = unix_mode {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
    }
    file.write_all(bytes)?;
    file.sync_all()
}

fn unique_temp_path(path: &Path, tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    path.with_file_name(format!(
        ".{file_name}.{tag}.{}.{}.{}",
        std::process::id(),
        nanos,
        seq
    ))
}

/// Atomically publish `bytes` to `path` only if `path` does not yet exist.
/// Writes and fsyncs a unique temp file first, then publishes via `hard_link` so
/// concurrent readers can NEVER observe a 0-byte or partially written file.
/// Returns `Ok(true)` if created, `Ok(false)` if another writer already created `path`.
fn atomic_create_if_absent(path: &Path, bytes: &[u8], unix_mode: Option<u32>) -> io::Result<bool> {
    if let Some(parent) = path.parent() {
        create_dir_with_mode(parent, unix_mode.map(|_| 0o700))?;
    }
    let tmp = unique_temp_path(path, "init");
    if let Err(err) = write_new_exclusive(&tmp, bytes, unix_mode) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let link_res = fs::hard_link(&tmp, path);
    match link_res {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(true)
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&tmp);
            Ok(false)
        }
        Err(err) if err.kind() == io::ErrorKind::Unsupported => {
            // Non-POSIX filesystems (e.g. FAT/exFAT) without hard links: atomic rename fallback.
            if let Err(ren_err) = fs::rename(&tmp, path) {
                let _ = fs::remove_file(&tmp);
                return Err(ren_err);
            }
            Ok(true)
        }
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            Err(err)
        }
    }
}

fn atomic_write_with_mode(path: &Path, bytes: &[u8], unix_mode: Option<u32>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        create_dir_with_mode(parent, unix_mode.map(|_| 0o700))?;
    }
    let tmp = unique_temp_path(path, "tmp");

    if let Err(err) = write_new_exclusive(&tmp, bytes, unix_mode) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_enforces_0600_even_with_stale_tmp_and_init_is_idempotent() {
        let base =
            std::env::temp_dir().join(format!("simple-weather-rs-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let cfg_path = base.join("simple-weather-rs").join("config.json");

        // Pre-seed a stale predictable .tmp.<pid> with loose permissions; new unique tmp must not reuse it
        fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        let stale_tmp = cfg_path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&stale_tmp, "stale").unwrap();

        let first = load_or_init_config(&cfg_path).unwrap();
        assert_eq!(first.city, "北京");
        let second = load_or_init_config(&cfg_path).unwrap();
        assert_eq!(second.city, "北京");

        let mut updated = second;
        updated.city = "海淀区".to_string();
        save_config(&cfg_path, &updated).unwrap();
        let reloaded = load_or_init_config(&cfg_path).unwrap();
        assert_eq!(reloaded.city, "海淀区");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
