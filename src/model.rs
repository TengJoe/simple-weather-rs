use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    OpenMeteo,
    Qweather,
}

impl ProviderKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenMeteo => "Open-Meteo",
            Self::Qweather => "和风天气",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WeatherSnapshot {
    pub schema_version: u32,
    pub fetched_at_unix: i64,
    pub observed_at: String,
    pub provider: ProviderKind,
    pub provider_label: String,
    pub city: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_en: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub current: CurrentWeather,
    pub hourly: Vec<HourlyPoint>,
    pub daily: Vec<DailyPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_locations: Vec<SavedLocationBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_location_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub official_warnings: Vec<OfficialWarning>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfficialWarning {
    pub id: String,
    pub headline: String,
    pub event: String,
    /// Normalized severity: "extreme", "severe", "moderate", "minor", "unknown"
    pub severity: String,
    /// Normalized level color for UI badge: "red", "orange", "yellow", "blue", "gray"
    pub level_color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedLocationBrief {
    pub city: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_en: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CurrentWeather {
    pub temp_c: f64,
    pub feels_like_c: f64,
    pub humidity_percent: u8,
    pub wind_speed_kmh: f64,
    #[serde(default)]
    pub wind_gusts_kmh: f64,
    pub wind_dir_deg: u16,
    pub pressure_hpa: f64,
    pub precipitation_mm: f64,
    pub precip_prob_percent: Option<u8>,
    pub cloud_cover_percent: u8,
    pub uv_index: f64,
    #[serde(default)]
    pub dew_point_c: Option<f64>,
    #[serde(default)]
    pub visibility_km: Option<f64>,
    #[serde(default)]
    pub sunrise: Option<String>,
    #[serde(default)]
    pub sunset: Option<String>,
    pub is_night: bool,
    pub condition_text: String,
    pub icon_name: String,
    /// Raw WMO weather code (0..=99) straight from the provider.
    ///
    /// `icon_name` collapses 28 codes into 7 pictures; the frontend needs the
    /// finer value to tell drizzle from downpour, freezing rain from rain, or
    /// a thunderstorm with hail from a plain one. Optional so a cache written
    /// by an older backend still deserialises.
    #[serde(default)]
    pub weather_code: Option<u16>,
    #[serde(default)]
    pub uv_index_max: Option<f64>,
    #[serde(default)]
    pub air_quality: Option<AirQuality>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AirQuality {
    pub aqi: u16,
    #[serde(default)]
    pub pm2_5: Option<f64>,
    #[serde(default)]
    pub pm10: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HourlyPoint {
    pub time_iso: String,
    pub label: String,
    pub temp_c: f64,
    pub precip_prob_percent: u8,
    pub is_night: bool,
    pub condition_text: String,
    pub icon_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyPoint {
    pub date: String,
    pub temp_min_c: f64,
    pub temp_max_c: f64,
    pub precip_prob_percent: u8,
    pub condition_text: String,
    pub icon_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CityCandidate {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
    pub admin1: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherIcon {
    Clear,
    FewClouds,
    Overcast,
    Fog,
    ShowersScattered,
    Showers,
    Snow,
    Storm,
}

impl WeatherIcon {
    /// Returns a GNOME Adwaita symbolic icon name verified present on GNOME 51.
    pub fn symbolic_name(self, is_night: bool) -> &'static str {
        match (self, is_night) {
            (Self::Clear, false) => "weather-clear-symbolic",
            (Self::Clear, true) => "weather-clear-night-symbolic",
            (Self::FewClouds, false) => "weather-few-clouds-symbolic",
            (Self::FewClouds, true) => "weather-few-clouds-night-symbolic",
            (Self::Overcast, _) => "weather-overcast-symbolic",
            (Self::Fog, _) => "weather-fog-symbolic",
            (Self::ShowersScattered, _) => "weather-showers-scattered-symbolic",
            (Self::Showers, _) => "weather-showers-symbolic",
            (Self::Snow, _) => "weather-snow-symbolic",
            (Self::Storm, _) => "weather-storm-symbolic",
        }
    }
}
