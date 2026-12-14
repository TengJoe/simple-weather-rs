use crate::model::CityCandidate;
use crate::providers::ProviderError;
use serde::Deserialize;
use std::collections::HashSet;

const NOMINATIM_ENDPOINT: &str = "https://nominatim.openstreetmap.org/search";

#[derive(Debug, Deserialize)]
struct NominatimResult {
    lat: String,
    lon: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    address: Option<NominatimAddress>,
}

#[derive(Debug, Deserialize, Default)]
struct NominatimAddress {
    #[serde(default)]
    road: Option<String>,
    #[serde(default)]
    neighbourhood: Option<String>,
    #[serde(default)]
    quarter: Option<String>,
    #[serde(default)]
    suburb: Option<String>,
    #[serde(default)]
    village: Option<String>,
    #[serde(default)]
    town: Option<String>,
    #[serde(default)]
    city_district: Option<String>,
    #[serde(default)]
    district: Option<String>,
    #[serde(default)]
    county: Option<String>,
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    municipality: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    country: Option<String>,
}

fn non_empty(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

fn accept_language(lang: &str) -> &'static str {
    if lang.trim().eq_ignore_ascii_case("en") {
        "en"
    } else {
        "zh-CN,zh"
    }
}

/// Query OpenStreetMap Nominatim for fine-grained districts, subdistricts, streets,
/// and landmarks. Callers MUST send at most one request per interactive search
/// (no concurrent bursts or retry storms) per Nominatim Usage Policy.
pub fn search_place(
    agent: &ureq::Agent,
    query: &str,
    lang: &str,
) -> Result<Vec<CityCandidate>, ProviderError> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let resp = agent
        .get(NOMINATIM_ENDPOINT)
        .set("Accept-Language", accept_language(lang))
        .query("q", q)
        .query("format", "jsonv2")
        .query("addressdetails", "1")
        .query("limit", "8")
        .query("accept-language", accept_language(lang))
        .call()?;
    let body = resp.into_string()?;
    parse_nominatim_response(&body, lang).map_err(ProviderError::Fatal)
}

pub fn parse_nominatim_response(json_str: &str, lang: &str) -> Result<Vec<CityCandidate>, String> {
    let items: Vec<NominatimResult> =
        serde_json::from_str(json_str).map_err(|e| format!("Nominatim JSON parse failed: {e}"))?;
    let is_en = lang.trim().eq_ignore_ascii_case("en");
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for r in items {
        let Ok(lat) = r.lat.trim().parse::<f64>() else {
            continue;
        };
        let Ok(lon) = r.lon.trim().parse::<f64>() else {
            continue;
        };
        if !lat.is_finite()
            || !lon.is_finite()
            || !(-90.0..=90.0).contains(&lat)
            || !(-180.0..=180.0).contains(&lon)
        {
            continue;
        }

        let display_parts: Vec<&str> = r
            .display_name
            .as_deref()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let addr = r.address.as_ref();

        let name = non_empty(r.name.as_deref())
            .or_else(|| addr.and_then(|a| non_empty(a.road.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.neighbourhood.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.suburb.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.quarter.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.village.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.town.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.city_district.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.district.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.county.as_deref())))
            .or_else(|| addr.and_then(|a| non_empty(a.city.as_deref())))
            .or_else(|| display_parts.first().copied())
            .unwrap_or("");
        if name.is_empty() {
            continue;
        }

        // Deduplicate on a ~500m grid so distinct streets/districts survive while exact duplicates merge.
        let key = ((lat * 200.0).round() as i64, (lon * 200.0).round() as i64);
        if !seen.insert(key) {
            continue;
        }

        let country = addr
            .and_then(|a| non_empty(a.country.as_deref()))
            .or_else(|| {
                if display_parts.len() > 1 {
                    display_parts.last().copied()
                } else {
                    None
                }
            })
            .unwrap_or("")
            .to_string();

        let mut hierarchy: Vec<&str> = Vec::new();
        if let Some(a) = addr {
            for field in [
                a.suburb.as_deref(),
                a.town.as_deref(),
                a.city_district.as_deref(),
                a.district.as_deref(),
                a.county.as_deref(),
                a.city.as_deref(),
                a.region.as_deref(),
                a.state.as_deref(),
                a.municipality.as_deref(),
            ] {
                if let Some(val) = non_empty(field) {
                    if val != name && val != country && !hierarchy.contains(&val) {
                        hierarchy.push(val);
                        if hierarchy.len() == 3 {
                            break;
                        }
                    }
                }
            }
        }
        if hierarchy.is_empty() && display_parts.len() > 2 {
            for part in &display_parts[1..display_parts.len() - 1] {
                if *part != name && *part != country && !hierarchy.contains(part) {
                    hierarchy.push(part);
                    if hierarchy.len() == 3 {
                        break;
                    }
                }
            }
        }

        let name_str = name.to_string();
        out.push(CityCandidate {
            name_zh: (!is_en).then(|| name_str.clone()),
            name_en: is_en.then(|| name_str.clone()),
            name: name_str,
            admin1: hierarchy.join(" · "),
            country,
            latitude: lat,
            longitude: lon,
            timezone: "auto".to_string(),
        });
    }

    Ok(out)
}

/// Detect district, subdistrict, street, road, or multi-part landmark queries where
/// OpenStreetMap Nominatim should take precedence over city-level Open-Meteo geocoding.
pub fn is_fine_grained_query(query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return false;
    }
    const CJK_SUBSTR_MARKERS: &[&str] = &[
        "街道",
        "新区",
        "高新区",
        "开发区",
        "园区",
        "广场",
        "公园",
        "大学",
        "小区",
        "社区",
        "大道",
    ];
    if CJK_SUBSTR_MARKERS.iter().any(|m| q.contains(m)) {
        return true;
    }
    // Single-char CJK suffixes (区/县/路/街/巷/弄/村/站) only count at the end of a >=3-char
    // name so city names like 镇江, 景德镇, 新乡, 萍乡, 剑桥 are never misclassified.
    let char_len = q.chars().count();
    if char_len >= 3 && q.ends_with(['区', '县', '路', '街', '巷', '弄', '村', '站']) {
        return true;
    }
    if q.contains(',') {
        return true;
    }
    let words: Vec<String> = q
        .split(|c: char| c.is_whitespace() || c == ',' || c == '.')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect();
    const EN_MARKERS: &[&str] = &[
        "street",
        "road",
        "rd",
        "avenue",
        "ave",
        "boulevard",
        "blvd",
        "lane",
        "ln",
        "drive",
        "dr",
        "district",
        "subdistrict",
        "borough",
        "ward",
        "township",
        "county",
        "square",
        "plaza",
        "park",
        "station",
        "campus",
        "university",
        "suburb",
    ];
    words
        .iter()
        .enumerate()
        .any(|(idx, w)| EN_MARKERS.contains(&w.as_str()) || (w == "st" && idx > 0))
}

fn coord_close(a: &CityCandidate, b: &CityCandidate, deg_tol: f64) -> bool {
    (a.latitude - b.latitude).abs() <= deg_tol && (a.longitude - b.longitude).abs() <= deg_tol
}

fn coord_dist_sq(a: &CityCandidate, b: &CityCandidate) -> f64 {
    let dlat = a.latitude - b.latitude;
    let dlon = a.longitude - b.longitude;
    dlat * dlat + dlon * dlon
}

fn normalize_place_name(s: &str) -> String {
    s.trim()
        .trim_end_matches('市')
        .trim_end_matches('省')
        .to_lowercase()
}

fn names_equivalent(nom_name: &str, om: &CityCandidate) -> bool {
    let n = normalize_place_name(nom_name);
    if n.is_empty() {
        return false;
    }
    [
        Some(om.name.as_str()),
        om.name_zh.as_deref(),
        om.name_en.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|cand| normalize_place_name(cand) == n)
}

/// Merge Open-Meteo (city-level, IANA timezone + bilingual pairs) and Nominatim
/// (district/street/landmark-level) candidates with query-aware ranking.
pub fn merge_candidates(
    query: &str,
    open_meteo: Vec<CityCandidate>,
    mut nominatim: Vec<CityCandidate>,
) -> Vec<CityCandidate> {
    if open_meteo.is_empty() {
        return nominatim;
    }
    if nominatim.is_empty() {
        return open_meteo;
    }

    // Borrow exact IANA timezone from the nearest nearby Open-Meteo candidate; only borrow
    // bilingual names when Nominatim and Open-Meteo refer to the same named place (never
    // overwrite a street/landmark like 王府井广场 with the parent city name Beijing).
    for nom in &mut nominatim {
        let nearest = open_meteo
            .iter()
            .filter(|o| coord_close(nom, o, 0.25))
            .min_by(|a, b| {
                coord_dist_sq(nom, a)
                    .partial_cmp(&coord_dist_sq(nom, b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(om) = nearest {
            if nom.timezone == "auto" && om.timezone != "auto" {
                nom.timezone = om.timezone.clone();
            }
            if coord_close(nom, om, 0.02) && names_equivalent(&nom.name, om) {
                if nom.name_zh.is_none() {
                    nom.name_zh = om.name_zh.clone();
                }
                if nom.name_en.is_none() {
                    nom.name_en = om.name_en.clone();
                }
            }
        }
    }

    let prefer_nominatim = is_fine_grained_query(query);
    let mut out = Vec::with_capacity(open_meteo.len() + nominatim.len());
    if prefer_nominatim {
        for cand in nominatim {
            out.push(cand);
        }
        for om in open_meteo {
            if !out.iter().any(|existing| coord_close(existing, &om, 0.005)) {
                out.push(om);
            }
        }
    } else {
        for om in open_meteo {
            out.push(om);
        }
        for nom in nominatim {
            if !out.iter().any(|existing| coord_close(existing, &nom, 0.08)) {
                out.push(nom);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chinese_subdistrict_and_street_payload() {
        let raw = r#"[
            {
                "lat": "30.2590128",
                "lon": "120.1302349",
                "name": "北山街道",
                "display_name": "北山街道, 西湖区, 杭州市, 浙江省, 中国",
                "address": {
                    "suburb": "北山街道",
                    "district": "西湖区",
                    "region": "杭州市",
                    "state": "浙江省",
                    "country": "中国"
                }
            },
            {
                "lat": "bad",
                "lon": "120.1",
                "name": "Invalid"
            }
        ]"#;
        let res = parse_nominatim_response(raw, "zh").unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "北山街道");
        assert_eq!(res[0].name_zh.as_deref(), Some("北山街道"));
        assert_eq!(res[0].name_en, None);
        assert_eq!(res[0].admin1, "西湖区 · 杭州市 · 浙江省");
        assert_eq!(res[0].country, "中国");
        assert_eq!(res[0].timezone, "auto");
        assert!((res[0].latitude - 30.2590).abs() < 1e-3);
    }

    #[test]
    fn parses_english_road_without_explicit_name() {
        let raw = r#"[
            {
                "lat": "40.7580",
                "lon": "-73.9855",
                "name": "",
                "display_name": "Broadway, Manhattan, New York, United States",
                "address": {
                    "road": "Broadway",
                    "suburb": "Manhattan",
                    "city": "New York",
                    "state": "New York",
                    "country": "United States"
                }
            }
        ]"#;
        let res = parse_nominatim_response(raw, "en").unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "Broadway");
        assert_eq!(res[0].name_en.as_deref(), Some("Broadway"));
        assert_eq!(res[0].admin1, "Manhattan · New York");
        assert_eq!(res[0].country, "United States");
    }

    #[test]
    fn classifies_fine_grained_vs_city_queries_and_merges_cleanly() {
        assert!(is_fine_grained_query("西湖区"));
        assert!(is_fine_grained_query("杭州市西湖区北山街道"));
        assert!(is_fine_grained_query("人民广场"));
        assert!(is_fine_grained_query("Times Square"));
        assert!(is_fine_grained_query("Brooklyn, New York"));
        assert!(!is_fine_grained_query("杭州"));
        assert!(!is_fine_grained_query("镇江"));
        assert!(!is_fine_grained_query("景德镇"));
        assert!(!is_fine_grained_query("新乡"));
        assert!(!is_fine_grained_query("New York"));
        assert!(!is_fine_grained_query("New York City"));
        assert!(!is_fine_grained_query("St. Louis"));
        assert!(!is_fine_grained_query("Boston"));

        let om = vec![CityCandidate {
            name: "杭州市".to_string(),
            name_zh: Some("杭州市".to_string()),
            name_en: Some("Hangzhou".to_string()),
            admin1: "浙江省".to_string(),
            country: "中国".to_string(),
            latitude: 30.27,
            longitude: 120.15,
            timezone: "Asia/Shanghai".to_string(),
        }];
        let nom_street = vec![CityCandidate {
            name: "北山街道".to_string(),
            name_zh: Some("北山街道".to_string()),
            name_en: None,
            admin1: "西湖区 · 杭州市 · 浙江省".to_string(),
            country: "中国".to_string(),
            latitude: 30.265,
            longitude: 120.145,
            timezone: "auto".to_string(),
        }];

        // Street query prioritizes Nominatim, inherits nearby IANA timezone, and MUST NOT
        // overwrite its bilingual name with the parent city's name ("Hangzhou").
        let street_merged = merge_candidates("北山街道", om.clone(), nom_street.clone());
        assert_eq!(street_merged[0].name, "北山街道");
        assert_eq!(street_merged[0].timezone, "Asia/Shanghai");
        assert_eq!(street_merged[0].name_en, None);

        // City query keeps Open-Meteo first
        let nom_city = vec![CityCandidate {
            name: "杭州市".to_string(),
            name_zh: Some("杭州市".to_string()),
            name_en: None,
            admin1: "浙江省".to_string(),
            country: "中国".to_string(),
            latitude: 30.28,
            longitude: 120.16,
            timezone: "auto".to_string(),
        }];
        let city_merged = merge_candidates("杭州", om, nom_city);
        assert_eq!(city_merged.len(), 1);
        assert_eq!(city_merged[0].name, "杭州市");
        assert_eq!(city_merged[0].name_en.as_deref(), Some("Hangzhou"));
    }
}
