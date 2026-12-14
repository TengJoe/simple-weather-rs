use crate::model::CityCandidate;
use crate::providers::open_meteo;
use crate::providers::ProviderError;
use serde::{Deserialize, Serialize};

const IPIP_ENDPOINT: &str = "https://myip.ipip.net/json";
const IPWHO_ENDPOINT: &str = "https://ipwho.is/";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AutoLocateResult {
    pub source: String,
    pub ip: String,
    pub city: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_en: Option<String>,
    pub region: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
struct IpipResponse {
    ret: String,
    data: Option<IpipData>,
}

#[derive(Debug, Deserialize)]
struct IpipData {
    ip: Option<String>,
    #[serde(default)]
    location: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct IpWhoResponse {
    ip: Option<String>,
    success: Option<bool>,
    message: Option<String>,
    country: Option<String>,
    region: Option<String>,
    city: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    timezone: Option<IpWhoTimezone>,
}

#[derive(Debug, Deserialize)]
struct IpWhoTimezone {
    id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedIpHint {
    pub ip: String,
    pub country: String,
    pub region: String,
    pub city: String,
}

pub fn parse_ipip_json(json_str: &str) -> Result<ParsedIpHint, String> {
    let parsed: IpipResponse =
        serde_json::from_str(json_str).map_err(|e| format!("ipip JSON parse failed: {e}"))?;
    if parsed.ret != "ok" {
        return Err(format!("ipip returned non-ok status: {}", parsed.ret));
    }
    let data = parsed
        .data
        .ok_or_else(|| "ipip response missing data".to_string())?;
    let country = data.location.first().map(|s| s.trim()).unwrap_or("");
    let region = data.location.get(1).map(|s| s.trim()).unwrap_or("");
    let raw_city = data.location.get(2).map(|s| s.trim()).unwrap_or("");
    let city = if raw_city.is_empty() {
        region
    } else {
        raw_city
    };

    if city.is_empty() || country == "局域网" || city.contains("本机") {
        return Err("ipip did not resolve a public city".to_string());
    }

    Ok(ParsedIpHint {
        ip: data.ip.unwrap_or_default(),
        country: country.to_string(),
        region: region.to_string(),
        city: city.to_string(),
    })
}

pub fn parse_ipwho_json(json_str: &str) -> Result<AutoLocateResult, String> {
    let parsed: IpWhoResponse =
        serde_json::from_str(json_str).map_err(|e| format!("ipwho JSON parse failed: {e}"))?;
    if parsed.success == Some(false) {
        return Err(format!(
            "ipwho geolocation failed: {}",
            parsed
                .message
                .unwrap_or_else(|| "unknown error".to_string())
        ));
    }
    let city = parsed
        .city
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ipwho response missing city".to_string())?;
    let lat = parsed
        .latitude
        .filter(|v| v.is_finite() && (-90.0..=90.0).contains(v))
        .ok_or_else(|| "ipwho response missing or invalid latitude".to_string())?;
    let lon = parsed
        .longitude
        .filter(|v| v.is_finite() && (-180.0..=180.0).contains(v))
        .ok_or_else(|| "ipwho response missing or invalid longitude".to_string())?;

    Ok(AutoLocateResult {
        source: "ipwho.is".to_string(),
        ip: parsed.ip.unwrap_or_default(),
        city_zh: None,
        city_en: Some(city.clone()),
        city,
        region: parsed.region.unwrap_or_default(),
        country: parsed.country.unwrap_or_default(),
        latitude: lat,
        longitude: lon,
        timezone: parsed
            .timezone
            .and_then(|tz| tz.id)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "auto".to_string()),
    })
}

fn strip_cn_suffix(s: &str) -> &str {
    s.trim()
        .trim_end_matches("省")
        .trim_end_matches("市")
        .trim_end_matches("自治区")
        .trim_end_matches("特别行政区")
}

fn is_china_country(country: &str) -> bool {
    let t = country.trim();
    t == "中国"
        || t.eq_ignore_ascii_case("china")
        || matches!(
            t,
            "香港"
                | "香港特别行政区"
                | "香港特別行政區"
                | "澳门"
                | "澳門"
                | "台湾"
                | "台灣"
                | "臺灣"
        )
        || t.eq_ignore_ascii_case("hong kong")
        || t.eq_ignore_ascii_case("macau")
        || t.eq_ignore_ascii_case("macao")
        || t.eq_ignore_ascii_case("taiwan")
}

fn names_match_score(cand_raw: &str, hint_base: &str) -> i32 {
    let cand_base = strip_cn_suffix(cand_raw);
    if hint_base.is_empty() || cand_base.is_empty() {
        return 0;
    }
    if cand_base.eq_ignore_ascii_case(hint_base) {
        40
    } else {
        let cl = cand_base.to_lowercase();
        let hl = hint_base.to_lowercase();
        if cl.contains(&hl) || hl.contains(&cl) {
            20
        } else {
            0
        }
    }
}

pub fn pick_best_candidate<'a>(
    candidates: &'a [CityCandidate],
    city_hint: &str,
    region_hint: &str,
    country_hint: &str,
) -> Option<&'a CityCandidate> {
    let city_base = strip_cn_suffix(city_hint);
    let region_base = strip_cn_suffix(region_hint);
    let want_china = is_china_country(country_hint);

    candidates
        .iter()
        .enumerate()
        .max_by_key(|(idx, c)| {
            let mut score: i32 = 0;
            if want_china {
                if is_china_country(&c.country) {
                    score += 100;
                }
            } else if !country_hint.is_empty() && c.country.eq_ignore_ascii_case(country_hint) {
                score += 100;
            }

            let admin_base = strip_cn_suffix(&c.admin1);
            if !region_base.is_empty()
                && !admin_base.is_empty()
                && admin_base
                    .to_lowercase()
                    .contains(&region_base.to_lowercase())
            {
                score += 50;
            }

            // Score across primary + bilingual names so cross-language queries (--lang en in CN
            // or --lang zh outside CN) still match accurately.
            let name_score = [
                Some(c.name.as_str()),
                c.name_zh.as_deref(),
                c.name_en.as_deref(),
            ]
            .into_iter()
            .flatten()
            .map(|n| names_match_score(n, city_base))
            .max()
            .unwrap_or(0);
            score += name_score;

            // Break ties in favor of earlier (higher-population) candidates.
            (score, std::cmp::Reverse(*idx))
        })
        .map(|(_, c)| c)
}

pub fn query_ipip(agent: &ureq::Agent, lang: &str) -> Result<AutoLocateResult, ProviderError> {
    let resp = agent.get(IPIP_ENDPOINT).call()?;
    let body = resp.into_string()?;
    let hint = parse_ipip_json(&body).map_err(ProviderError::Fatal)?;
    // Use ipwho.is when outside mainland China/HK/MO/TW or non-China IP
    if hint.country != "中国" {
        return Err(ProviderError::Fatal(format!(
            "non-CN IP detected ({}), trying fallback",
            hint.country
        )));
    }

    let candidates = open_meteo::search_city(agent, &hint.city, lang)?;
    let best = pick_best_candidate(&candidates, &hint.city, &hint.region, &hint.country)
        .ok_or_else(|| ProviderError::Fatal(format!("no geocoding match for {}", hint.city)))?;

    Ok(AutoLocateResult {
        source: "ipip.net+open-meteo".to_string(),
        ip: hint.ip,
        city: best.name.clone(),
        city_zh: best.name_zh.clone().or_else(|| Some(hint.city.clone())),
        city_en: best.name_en.clone(),
        region: if best.admin1.is_empty() {
            hint.region
        } else {
            best.admin1.clone()
        },
        country: if best.country.is_empty() {
            hint.country
        } else {
            best.country.clone()
        },
        latitude: best.latitude,
        longitude: best.longitude,
        timezone: best.timezone.clone(),
    })
}

pub fn query_ipwho(agent: &ureq::Agent, lang: &str) -> Result<AutoLocateResult, ProviderError> {
    let resp = agent.get(IPWHO_ENDPOINT).call()?;
    let body = resp.into_string()?;
    let mut res = parse_ipwho_json(&body).map_err(ProviderError::Fatal)?;
    // Best-effort bilingual city enrichment via Open-Meteo geocoding without failing ipwho.
    // Guard with coordinate proximity (<= 0.5 deg) so cross-language ambiguity never assigns a wrong city.
    if let Ok(candidates) = open_meteo::search_city(agent, &res.city, lang) {
        let nearby: Vec<CityCandidate> = candidates
            .into_iter()
            .filter(|c| {
                (c.latitude - res.latitude).abs() <= 0.5
                    && (c.longitude - res.longitude).abs() <= 0.5
            })
            .collect();
        if let Some(best) = pick_best_candidate(&nearby, &res.city, &res.region, &res.country) {
            let zh = best.name_zh.clone();
            let en = best.name_en.clone().or_else(|| res.city_en.clone());
            if lang.eq_ignore_ascii_case("en") {
                if let Some(ref e) = en {
                    res.city = e.clone();
                }
            } else if let Some(ref z) = zh {
                res.city = z.clone();
            }
            res.city_zh = zh;
            res.city_en = en;
        }
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipip_china_payload_including_municipalities() {
        let hangzhou = r#"{"ret":"ok","data":{"ip":"2001:db8::1","location":["中国","浙江","杭州","","电信"]}}"#;
        let parsed = parse_ipip_json(hangzhou).unwrap();
        assert_eq!(parsed.country, "中国");
        assert_eq!(parsed.region, "浙江");
        assert_eq!(parsed.city, "杭州");

        let beijing =
            r#"{"ret":"ok","data":{"ip":"198.51.100.1","location":["中国","北京","","","联通"]}}"#;
        let parsed_bj = parse_ipip_json(beijing).unwrap();
        assert_eq!(parsed_bj.city, "北京");
    }

    #[test]
    fn parses_ipwho_fallback_payload() {
        let raw = r#"{"ip":"203.0.113.5","success":true,"country":"Japan","region":"Tokyo","city":"Tokyo","latitude":35.6895,"longitude":139.6917,"timezone":{"id":"Asia/Tokyo"}}"#;
        let res = parse_ipwho_json(raw).unwrap();
        assert_eq!(res.source, "ipwho.is");
        assert_eq!(res.city, "Tokyo");
        assert_eq!(res.timezone, "Asia/Tokyo");
        assert!((res.latitude - 35.6895).abs() < 1e-4);
    }

    #[test]
    fn picks_candidate_matching_region_and_country() {
        let candidates = vec![
            CityCandidate {
                name: "Hangzhou".to_string(),
                name_zh: None,
                name_en: Some("Hangzhou".to_string()),
                admin1: "Maryland".to_string(),
                country: "United States".to_string(),
                latitude: 39.0,
                longitude: -76.0,
                timezone: "America/New_York".to_string(),
            },
            CityCandidate {
                name: "杭州市".to_string(),
                name_zh: Some("杭州市".to_string()),
                name_en: Some("Hangzhou".to_string()),
                admin1: "浙江省".to_string(),
                country: "中国".to_string(),
                latitude: 30.27,
                longitude: 120.15,
                timezone: "Asia/Shanghai".to_string(),
            },
        ];
        let best = pick_best_candidate(&candidates, "杭州", "浙江", "中国").unwrap();
        assert_eq!(best.name, "杭州市");
        assert_eq!(best.timezone, "Asia/Shanghai");

        // Cross-language match (CN IP hint with --lang en Open-Meteo results) + tie-breaking favors earlier (larger) city
        let en_cands = vec![
            CityCandidate {
                name: "Hangzhou".to_string(),
                name_zh: Some("杭州市".to_string()),
                name_en: Some("Hangzhou".to_string()),
                admin1: "Zhejiang".to_string(),
                country: "China".to_string(),
                latitude: 30.27,
                longitude: 120.15,
                timezone: "Asia/Shanghai".to_string(),
            },
            CityCandidate {
                name: "Hangzhou Village".to_string(),
                name_zh: Some("杭州村".to_string()),
                name_en: Some("Hangzhou Village".to_string()),
                admin1: "Zhejiang".to_string(),
                country: "China".to_string(),
                latitude: 30.50,
                longitude: 120.30,
                timezone: "Asia/Shanghai".to_string(),
            },
        ];
        let best_en = pick_best_candidate(&en_cands, "杭州", "浙江", "中国").unwrap();
        assert_eq!(best_en.name, "Hangzhou");
    }

    #[test]
    fn rejects_invalid_or_lan_ip_geolocation_payloads() {
        let ipwho_fail = r#"{"ip":"127.0.0.1","success":false,"message":"reserved range"}"#;
        assert!(parse_ipwho_json(ipwho_fail).is_err());

        let ipwho_bad_coords =
            r#"{"ip":"1.1.1.1","success":true,"city":"Sydney","latitude":null,"longitude":151.2}"#;
        assert!(parse_ipwho_json(ipwho_bad_coords).is_err());

        let ipwho_oob =
            r#"{"ip":"1.1.1.1","success":true,"city":"Sydney","latitude":95.0,"longitude":151.2}"#;
        assert!(parse_ipwho_json(ipwho_oob).is_err());

        let ipip_lan =
            r#"{"ret":"ok","data":{"ip":"192.168.1.1","location":["局域网","局域网",""]}}"#;
        assert!(parse_ipip_json(ipip_lan).is_err());

        assert!(pick_best_candidate(&[], "杭州", "浙江", "中国").is_none());
    }
}
