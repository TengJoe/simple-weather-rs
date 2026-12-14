use crate::config::AppConfig;
use crate::model::OfficialWarning;
use serde::Deserialize;
use std::collections::HashSet;
use std::time::Duration;

const NMC_ALARM_ENDPOINT: &str = "https://www.nmc.cn/rest/findAlarm";
const NMC_REFERER: &str = "https://www.nmc.cn/";
const NMC_BROWSER_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const NOAA_ALERTS_ENDPOINT: &str = "https://api.weather.gov/alerts/active";
const MAX_WARNINGS: usize = 4;

fn build_warning_agent(ua: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(6))
        .user_agent(ua)
        .build()
}

pub fn severity_rank(severity: &str) -> u8 {
    match severity.trim().to_ascii_lowercase().as_str() {
        "extreme" => 4,
        "severe" => 3,
        "moderate" => 2,
        "minor" => 1,
        _ => 0,
    }
}

fn color_from_severity(severity: &str) -> &'static str {
    match severity.trim().to_ascii_lowercase().as_str() {
        "extreme" => "red",
        "severe" => "orange",
        "moderate" => "yellow",
        "minor" => "blue",
        _ => "gray",
    }
}

fn normalize_severity(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "extreme" => "extreme",
        "severe" => "severe",
        "moderate" => "moderate",
        "minor" => "minor",
        _ => "unknown",
    }
}

fn normalize_color(raw: &str, fallback_severity: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "red" | "purple" => "red",
        "orange" | "amber" => "orange",
        "yellow" => "yellow",
        "blue" => "blue",
        "gray" | "grey" | "white" | "green" => "gray",
        _ => color_from_severity(fallback_severity),
    }
}

fn sort_and_cap(mut warnings: Vec<OfficialWarning>) -> Vec<OfficialWarning> {
    let mut seen_ids = HashSet::new();
    warnings.retain(|w| !w.id.trim().is_empty() && seen_ids.insert(w.id.clone()));
    warnings.sort_by(|a, b| {
        severity_rank(&b.severity)
            .cmp(&severity_rank(&a.severity))
            .then_with(|| b.issued_at.cmp(&a.issued_at))
    });
    warnings.truncate(MAX_WARNINGS);
    warnings
}

fn truncate_text(raw: &str, max_chars: usize) -> String {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        return normalized;
    }
    let mut out: String = normalized
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    out.push('…');
    out
}

pub fn is_mainland_china(cfg: &AppConfig) -> bool {
    let tz = cfg.timezone.trim();
    if matches!(
        tz,
        "Asia/Shanghai" | "Asia/Urumqi" | "Asia/Chongqing" | "Asia/Harbin"
    ) {
        return true;
    }
    if tz.is_empty() || tz.eq_ignore_ascii_case("auto") {
        let in_box =
            (18.2..=53.6).contains(&cfg.latitude) && (73.5..=135.1).contains(&cfg.longitude);
        let is_tw = cfg.latitude < 25.4 && cfg.longitude > 119.3;
        let is_hk_mo = cfg.latitude < 22.6 && (113.4..=114.6).contains(&cfg.longitude);
        let has_zh = cfg
            .city_zh
            .as_deref()
            .is_some_and(|s| s.chars().any(is_cjk))
            || cfg.city.chars().any(is_cjk);
        return in_box && !is_tw && !is_hk_mo && has_zh;
    }
    false
}

pub fn is_united_states(cfg: &AppConfig) -> bool {
    let tz = cfg.timezone.trim();
    matches!(
        tz,
        "America/New_York"
            | "America/Chicago"
            | "America/Denver"
            | "America/Los_Angeles"
            | "America/Phoenix"
            | "America/Anchorage"
            | "America/Juneau"
            | "America/Sitka"
            | "America/Yakutat"
            | "America/Nome"
            | "America/Adak"
            | "America/Metlakatla"
            | "America/Detroit"
            | "America/Boise"
            | "America/Menominee"
            | "Pacific/Honolulu"
            | "America/Puerto_Rico"
    ) || tz.starts_with("America/Indiana/")
        || tz.starts_with("America/Kentucky/")
        || tz.starts_with("America/North_Dakota/")
}

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

/// Fetch best-effort official regional warnings for Open-Meteo or fallback paths.
/// Never fails the parent weather fetch when a regional feed is unreachable.
pub fn fetch_regional_warnings(cfg: &AppConfig) -> Vec<OfficialWarning> {
    if is_mainland_china(cfg) {
        return fetch_nmc_warnings(cfg);
    }
    if is_united_states(cfg) {
        return fetch_noaa_warnings(cfg);
    }
    Vec::new()
}

// ============================================================================
// Mainland China — NMC Official Alarm Feed (Zero-Key)
// ============================================================================

#[derive(Debug, Deserialize)]
struct NmcResponse {
    #[serde(default)]
    code: i32,
    data: Option<NmcData>,
}

#[derive(Debug, Deserialize)]
struct NmcData {
    page: Option<NmcPage>,
}

#[derive(Debug, Deserialize)]
struct NmcPage {
    #[serde(default)]
    list: Vec<NmcAlarmItem>,
}

#[derive(Debug, Deserialize)]
struct NmcAlarmItem {
    #[serde(default)]
    alertid: String,
    #[serde(default)]
    issuetime: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    pic: String,
}

fn common_en_city_to_zh(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "changsha" => Some("长沙"),
        "beijing" => Some("北京"),
        "shanghai" => Some("上海"),
        "guangzhou" => Some("广州"),
        "shenzhen" => Some("深圳"),
        "chengdu" => Some("成都"),
        "hangzhou" => Some("杭州"),
        "wuhan" => Some("武汉"),
        "nanjing" => Some("南京"),
        "xi'an" | "xian" => Some("西安"),
        "chongqing" => Some("重庆"),
        "suzhou" => Some("苏州"),
        "tianjin" => Some("天津"),
        "harbin" => Some("哈尔滨"),
        "urumqi" => Some("乌鲁木齐"),
        "kunming" => Some("昆明"),
        "xiamen" => Some("厦门"),
        "qingdao" => Some("青岛"),
        "zhengzhou" => Some("郑州"),
        "jinan" => Some("济南"),
        "hefei" => Some("合肥"),
        "fuzhou" => Some("福州"),
        "nanchang" => Some("南昌"),
        "guiyang" => Some("贵阳"),
        "nanning" => Some("南宁"),
        "lanzhou" => Some("兰州"),
        "taiyuan" => Some("太原"),
        "shijiazhuang" => Some("石家庄"),
        "shenyang" => Some("沈阳"),
        "changchun" => Some("长春"),
        "hohhot" => Some("呼和浩特"),
        "haikou" => Some("海口"),
        "sanya" => Some("三亚"),
        "lhasa" => Some("拉萨"),
        "xining" => Some("西宁"),
        "yinchuan" => Some("银川"),
        _ => None,
    }
}

pub(crate) fn extract_china_city_stems(cfg: &AppConfig) -> Vec<String> {
    let mut stems = Vec::new();
    let mut push_candidate = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !trimmed.chars().any(is_cjk) {
            return;
        }
        let base = trimmed
            .split(['·', ',', '，', ' '])
            .next()
            .unwrap_or(trimmed)
            .trim();
        if base.is_empty() {
            return;
        }
        stems.push(base.to_string());
        for suffix in ["自治州", "地区", "市", "县", "区", "盟"] {
            if let Some(stripped) = base.strip_suffix(suffix) {
                if stripped.chars().count() >= 2 {
                    stems.push(stripped.to_string());
                }
                break;
            }
        }
    };

    if let Some(zh) = cfg.city_zh.as_deref() {
        push_candidate(zh);
    }
    push_candidate(&cfg.city);
    if let Some(mapped) = common_en_city_to_zh(&cfg.city) {
        push_candidate(mapped);
    }
    if let Some(en) = cfg.city_en.as_deref() {
        if let Some(mapped) = common_en_city_to_zh(en) {
            push_candidate(mapped);
        }
    }
    stems.sort();
    stems.dedup();
    stems
}

pub fn matches_china_city(title: &str, cfg: &AppConfig) -> bool {
    let stems = extract_china_city_stems(cfg);
    if stems.is_empty() {
        return false;
    }
    let issuer = title.split("发布").next().unwrap_or(title);
    stems.iter().any(|stem| {
        if stem.ends_with(['市', '县', '区', '州', '盟']) || stem.ends_with("地区") {
            return issuer.contains(stem);
        }
        let boundary_forms = [
            format!("{stem}市"),
            format!("{stem}县"),
            format!("{stem}区"),
            format!("{stem}地区"),
            format!("{stem}自治州"),
            format!("{stem}盟"),
            format!("{stem}气象台"),
        ];
        boundary_forms.iter().any(|f| issuer.contains(f))
    })
}

fn nmc_level_from_item(title: &str, pic: &str) -> (&'static str, &'static str) {
    if title.contains("红色") || pic.ends_with("001.png") {
        ("red", "extreme")
    } else if title.contains("橙色") || pic.ends_with("002.png") {
        ("orange", "severe")
    } else if title.contains("黄色") || pic.ends_with("003.png") {
        ("yellow", "moderate")
    } else if title.contains("蓝色") || pic.ends_with("004.png") {
        ("blue", "minor")
    } else {
        ("gray", "unknown")
    }
}

fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn extract_nmc_detail_text(html: &str) -> Option<String> {
    let start = html
        .find("id=alarmtext")
        .or_else(|| html.find("id=\"alarmtext\""))?;
    let after = &html[start..];
    let gt = after.find('>')?;
    let body_start = &after[gt + 1..];
    let end = body_start.find("</div>")?;
    let text = strip_html_tags(&body_start[..end]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(truncate_text(trimmed, 260))
    }
}

pub fn parse_nmc_alarm_response(json_str: &str, cfg: &AppConfig) -> Vec<OfficialWarning> {
    let Ok(parsed) = serde_json::from_str::<NmcResponse>(json_str) else {
        return Vec::new();
    };
    if parsed.code != 0 {
        return Vec::new();
    }
    let items = parsed
        .data
        .and_then(|d| d.page)
        .map(|p| p.list)
        .unwrap_or_default();

    let mut out = Vec::new();
    for item in items {
        let title = item.title.trim();
        if title.is_empty() || item.alertid.trim().is_empty() || !matches_china_city(title, cfg) {
            continue;
        }
        let (color, severity) = nmc_level_from_item(title, &item.pic);
        let mut parts = title.splitn(2, "发布");
        let sender = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let event = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(title)
            .to_string();
        out.push(OfficialWarning {
            id: item.alertid,
            headline: title.to_string(),
            event,
            severity: severity.to_string(),
            level_color: color.to_string(),
            sender,
            issued_at: (!item.issuetime.trim().is_empty()).then_some(item.issuetime),
            expires_at: None,
            description: None,
            source: "NMC China".to_string(),
        });
    }
    sort_and_cap(out)
}

fn fetch_nmc_warnings(cfg: &AppConfig) -> Vec<OfficialWarning> {
    let agent = build_warning_agent(NMC_BROWSER_UA);
    let Ok(resp) = agent
        .get(NMC_ALARM_ENDPOINT)
        .set("Referer", NMC_REFERER)
        .set("Accept", "application/json, text/plain, */*")
        .query("pageNo", "1")
        .query("pageSize", "300")
        .call()
    else {
        return Vec::new();
    };
    let Ok(body) = resp.into_string() else {
        return Vec::new();
    };
    let mut warnings = parse_nmc_alarm_response(&body, cfg);
    if warnings.is_empty() {
        return warnings;
    }

    // Best-effort detail fetch only for the top 2 matched alerts (saves bandwidth when 0 matches).
    if let Ok(parsed) = serde_json::from_str::<NmcResponse>(&body) {
        let url_by_id: std::collections::HashMap<String, String> = parsed
            .data
            .and_then(|d| d.page)
            .map(|p| p.list)
            .unwrap_or_default()
            .into_iter()
            .filter(|x| x.url.starts_with("/publish/alarm/"))
            .map(|x| (x.alertid, x.url))
            .collect();

        for w in warnings.iter_mut().take(2) {
            if let Some(rel_url) = url_by_id.get(&w.id) {
                let full_url = format!("https://www.nmc.cn{rel_url}");
                if let Ok(r) = agent.get(&full_url).set("Referer", NMC_REFERER).call() {
                    if let Ok(html) = r.into_string() {
                        w.description = extract_nmc_detail_text(&html);
                    }
                }
            }
        }
    }
    warnings
}

// ============================================================================
// United States — NOAA / NWS Active Alerts API (Zero-Key)
// ============================================================================

#[derive(Debug, Deserialize)]
struct NoaaCollection {
    #[serde(default)]
    features: Vec<NoaaFeature>,
}

#[derive(Debug, Deserialize)]
struct NoaaFeature {
    properties: NoaaProperties,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoaaProperties {
    #[serde(default)]
    id: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    headline: Option<String>,
    #[serde(default)]
    sender_name: Option<String>,
    #[serde(default)]
    effective: Option<String>,
    #[serde(default)]
    expires: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

pub fn parse_noaa_alerts_response(json_str: &str) -> Vec<OfficialWarning> {
    let Ok(parsed) = serde_json::from_str::<NoaaCollection>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for feat in parsed.features {
        let p = feat.properties;
        if let Some(status) = p.status.as_deref() {
            if !status.eq_ignore_ascii_case("actual") {
                continue;
            }
        }
        let sev = normalize_severity(p.severity.as_deref().unwrap_or("unknown"));
        let color = color_from_severity(sev);
        let event = p
            .event
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Weather Alert")
            .to_string();
        let headline = p
            .headline
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&event)
            .to_string();
        let desc = p
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| truncate_text(d, 260));
        out.push(OfficialWarning {
            id: p.id,
            headline,
            event,
            severity: sev.to_string(),
            level_color: color.to_string(),
            sender: p.sender_name.filter(|s| !s.trim().is_empty()),
            issued_at: p.effective.filter(|s| !s.trim().is_empty()),
            expires_at: p.expires.filter(|s| !s.trim().is_empty()),
            description: desc,
            source: "NOAA NWS".to_string(),
        });
    }
    sort_and_cap(out)
}

fn fetch_noaa_warnings(cfg: &AppConfig) -> Vec<OfficialWarning> {
    let agent = build_warning_agent(
        "simple-weather-rs/0.1.0 (+https://github.com/TengJoe/simple-weather-rs)",
    );
    let point = format!("{:.4},{:.4}", cfg.latitude, cfg.longitude);
    let Ok(resp) = agent
        .get(NOAA_ALERTS_ENDPOINT)
        .set("Accept", "application/geo+json")
        .query("point", &point)
        .call()
    else {
        return Vec::new();
    };
    let Ok(body) = resp.into_string() else {
        return Vec::new();
    };
    parse_noaa_alerts_response(&body)
}

// ============================================================================
// QWeather Weather Alert v1 (Global, Uses Existing QWeather API Key)
// ============================================================================

#[derive(Debug, Deserialize)]
struct QwAlertResponse {
    #[serde(default)]
    alerts: Vec<QwAlertItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QwAlertItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    sender_name: Option<String>,
    #[serde(default)]
    issued_time: Option<String>,
    #[serde(default)]
    expire_time: Option<String>,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    color: Option<QwAlertColor>,
    #[serde(default)]
    event_type: Option<QwEventType>,
    #[serde(default)]
    headline: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct QwAlertColor {
    #[serde(default)]
    code: Option<String>,
}

#[derive(Debug, Deserialize)]
struct QwEventType {
    #[serde(default)]
    name: Option<String>,
}

pub fn parse_qweather_alerts_response(json_str: &str) -> Result<Vec<OfficialWarning>, String> {
    let parsed: QwAlertResponse = serde_json::from_str(json_str)
        .map_err(|e| format!("QWeather alert JSON parse failed: {e}"))?;
    let mut out = Vec::new();
    for item in parsed.alerts {
        let sev = normalize_severity(item.severity.as_deref().unwrap_or("unknown"));
        let raw_color = item
            .color
            .as_ref()
            .and_then(|c| c.code.as_deref())
            .unwrap_or("");
        let color = normalize_color(raw_color, sev);
        let event = item
            .event_type
            .as_ref()
            .and_then(|e| e.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Weather Alert")
            .to_string();
        let headline = item
            .headline
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&event)
            .to_string();
        let desc = item
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| truncate_text(d, 260));
        out.push(OfficialWarning {
            id: item.id,
            headline,
            event,
            severity: sev.to_string(),
            level_color: color.to_string(),
            sender: item.sender_name.filter(|s| !s.trim().is_empty()),
            issued_at: item.issued_time.filter(|s| !s.trim().is_empty()),
            expires_at: item.expire_time.filter(|s| !s.trim().is_empty()),
            description: desc,
            source: "QWeather".to_string(),
        });
    }
    Ok(sort_and_cap(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn china_cfg(city: &str, city_zh: Option<&str>) -> AppConfig {
        AppConfig {
            city: city.into(),
            city_zh: city_zh.map(str::to_string),
            latitude: 30.2741,
            longitude: 120.1551,
            timezone: "Asia/Shanghai".into(),
            ..AppConfig::default()
        }
    }

    #[test]
    fn matches_china_city_avoids_false_positives() {
        let cfg = china_cfg("南京市", Some("南京市"));
        assert!(matches_china_city(
            "江苏省南京市气象台发布大风蓝色预警信号",
            &cfg
        ));
        assert!(matches_china_city(
            "江苏省南京市鼓楼区气象台发布雷雨大风黄色预警信号",
            &cfg
        ));
        assert!(matches_china_city(
            "江苏省南京县气象台发布暴雨橙色预警信号",
            &cfg
        ));
        assert!(!matches_china_city(
            "江苏省南通市如皋县气象台发布大风蓝色预警信号",
            &cfg
        ));
        assert!(!matches_china_city(
            "四川省巴中市南江县南京镇气象站发布大风蓝色预警信号",
            &cfg
        ));
    }

    #[test]
    fn parses_nmc_alarm_json_and_detail_html() {
        let cfg = china_cfg("宁波", Some("宁波市"));
        let json = r#"{
            "code": 0,
            "msg": "success",
            "data": {
                "page": {
                    "list": [
                        {
                            "alertid": "330200_202612071128",
                            "issuetime": "2026/12/07 11:28",
                            "title": "浙江省宁波市气象台发布大风蓝色预警信号",
                            "url": "/publish/alarm/330200_202612071128.html",
                            "pic": "https://image.nmc.cn/assets/img/alarm/p0007004.png"
                        },
                        {
                            "alertid": "361100_202612071140",
                            "issuetime": "2026/12/07 11:40",
                            "title": "江西省上饶市气象台发布大风红色预警信号",
                            "url": "/publish/alarm/361100_202612071140.html",
                            "pic": "https://image.nmc.cn/assets/img/alarm/p0007001.png"
                        }
                    ]
                }
            }
        }"#;
        let warnings = parse_nmc_alarm_response(json, &cfg);
        assert_eq!(warnings.len(), 1);
        let w = &warnings[0];
        assert_eq!(w.id, "330200_202612071128");
        assert_eq!(w.level_color, "blue");
        assert_eq!(w.severity, "minor");
        assert_eq!(w.sender.as_deref(), Some("浙江省宁波市气象台"));
        assert_eq!(w.event, "大风蓝色预警信号");
        assert_eq!(w.source, "NMC China");

        let html = r#"<div id=alarmtext><p>宁波市气象台2026年12月7日11时28分发布大风蓝色预警信号：预计未来24小时将出现6～7级大风。</p></div>"#;
        assert_eq!(
            extract_nmc_detail_text(html).as_deref(),
            Some("宁波市气象台2026年12月7日11时28分发布大风蓝色预警信号：预计未来24小时将出现6～7级大风。")
        );
    }

    #[test]
    fn parses_noaa_alerts_geojson_by_severity_order() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "properties": {
                        "id": "urn:oid:1",
                        "status": "Actual",
                        "event": "High Surf Advisory",
                        "severity": "Minor",
                        "headline": "High Surf Advisory until tonight",
                        "senderName": "NWS San Francisco CA"
                    }
                },
                {
                    "properties": {
                        "id": "urn:oid:2",
                        "status": "Actual",
                        "event": "Tornado Warning",
                        "severity": "Extreme",
                        "headline": "Tornado Warning issued",
                        "senderName": "NWS Norman OK",
                        "description": "Take cover immediately."
                    }
                },
                {
                    "properties": {
                        "id": "urn:oid:test",
                        "status": "Test",
                        "event": "Test Message",
                        "severity": "Severe"
                    }
                }
            ]
        }"#;
        let warnings = parse_noaa_alerts_response(json);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0].id, "urn:oid:2");
        assert_eq!(warnings[0].level_color, "red");
        assert_eq!(warnings[0].severity, "extreme");
        assert_eq!(warnings[1].id, "urn:oid:1");
        assert_eq!(warnings[1].level_color, "blue");
    }

    #[test]
    fn parses_qweather_alert_v1_json() {
        let json = r#"{
            "alerts": [
                {
                    "id": "20261207001",
                    "senderName": "NWS",
                    "issuedTime": "2026-12-07T08:00Z",
                    "expireTime": "2026-12-07T20:00Z",
                    "severity": "severe",
                    "color": { "code": "orange" },
                    "eventType": { "name": "Strong Wind" },
                    "headline": "Strong Wind Warning - Orange",
                    "description": "Gusts up to 110 km/h."
                }
            ]
        }"#;
        let warnings = parse_qweather_alerts_response(json).expect("valid qweather alerts");
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].level_color, "orange");
        assert_eq!(warnings[0].severity, "severe");
        assert_eq!(warnings[0].source, "QWeather");
    }
}
