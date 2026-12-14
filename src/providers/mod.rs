pub mod locate;
pub mod nmc;
pub mod nominatim;
pub mod open_meteo;
pub mod qweather;
pub mod warnings;

use crate::config::AppConfig;
use crate::model::{CityCandidate, ProviderKind, WeatherSnapshot};
use locate::AutoLocateResult;
use std::time::Duration;

/// Why a provider call failed.
///
/// Keeping the network error typed (instead of flattening everything to a
/// `String` at the call site) is what lets [`retry_transient`] classify by
/// error kind rather than by substring matching on a formatted message.
#[derive(Debug)]
pub enum ProviderError {
    /// The HTTP request itself failed. Retryability depends on the kind.
    /// Boxed because `ureq::Error` is ~272 bytes, which would otherwise inflate
    /// every `Result` in the provider call chain.
    Net(Box<ureq::Error>),
    /// Reading the response body failed (timeout, reset mid-body).
    Read(std::io::Error),
    /// Deterministic failure: bad config, parse error, validation.
    /// Retrying cannot change the outcome.
    Fatal(String),
}

impl From<ureq::Error> for ProviderError {
    fn from(e: ureq::Error) -> Self {
        ProviderError::Net(Box::new(e))
    }
}

impl From<std::io::Error> for ProviderError {
    fn from(e: std::io::Error) -> Self {
        ProviderError::Read(e)
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&describe_error(self))
    }
}

fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .user_agent("simple-weather-rs/0.1.0 (+https://github.com/TengJoe/simple-weather-rs)")
        .build()
}

fn build_nominatim_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout(Duration::from_secs(6))
        .user_agent("simple-weather-rs/0.1.0 (+https://github.com/TengJoe/simple-weather-rs)")
        .build()
}

/// Whether a fresh attempt could plausibly succeed for this error kind.
///
/// Extracted as a pure function on `ErrorKind` so every variant is testable
/// without constructing ureq internals.
fn kind_is_transient(kind: ureq::ErrorKind) -> bool {
    match kind {
        // DNS can recover (resolver restart, tunnel re-establish), though
        // ureq cannot interrupt a slow lookup, so this is best-effort.
        ureq::ErrorKind::Dns => true,
        // Connection-level failures: connect timeout, TLS handshake timeout
        // (reported as EAGAIN / os error 11), refused, reset.
        ureq::ErrorKind::ConnectionFailed | ureq::ErrorKind::Io => true,
        // Proxy misconfiguration is not transient.
        ureq::ErrorKind::ProxyConnect | ureq::ErrorKind::ProxyUnauthorized => false,
        // Deterministic: retrying cannot change the outcome.
        ureq::ErrorKind::InvalidUrl
        | ureq::ErrorKind::UnknownScheme
        | ureq::ErrorKind::InsecureRequestHttpsOnly
        | ureq::ErrorKind::TooManyRedirects
        | ureq::ErrorKind::BadStatus
        | ureq::ErrorKind::BadHeader
        | ureq::ErrorKind::InvalidProxyUrl
        | ureq::ErrorKind::HTTP => false,
    }
}

/// A response arrived, so the network works. Only server-side conditions are
/// worth retrying; 4xx other than 429 will fail identically.
fn status_is_transient(code: u16) -> bool {
    code == 429 || code >= 500
}

fn is_transient_net(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Status(code, _) => status_is_transient(*code),
        ureq::Error::Transport(t) => kind_is_transient(t.kind()),
    }
}

/// Name the stage a transport failure happened in.
///
/// The raw ureq message for a TLS-handshake timeout is
/// "tls connection init failed: Resource temporarily unavailable (os error 11)"
/// — which reads like a network outage. On Linux, `SO_RCVTIMEO` expiry during
/// the rustls handshake surfaces as EAGAIN, not ETIMEDOUT, and ureq performs
/// the handshake before wrapping the socket in `DeadlineStream`, so its
/// WouldBlock -> TimedOut normalisation never applies. Naming the stage keeps
/// the journal honest.
fn classify_stage(message: Option<&str>) -> &'static str {
    match message {
        Some(m) if m.contains("tls connection init failed") => "TLS handshake",
        Some(m) if m.contains("Connect error") => "TCP connect",
        Some(m) if m.contains("resolve dns name") => "DNS lookup",
        _ => "transport",
    }
}

fn describe_net(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, _) => format!("HTTP status {code}"),
        ureq::Error::Transport(t) => {
            let stage = classify_stage(t.message());
            // Walk the source chain so the underlying io::Error (os error 11,
            // 111, 104, ...) stays visible for diagnosis.
            let mut detail = String::new();
            let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(t);
            while let Some(e) = src {
                detail.push_str(": ");
                detail.push_str(&e.to_string());
                src = e.source();
            }
            format!("{stage} failed ({}){detail}", t.kind())
        }
    }
}

fn describe_error(err: &ProviderError) -> String {
    match err {
        ProviderError::Net(e) => describe_net(e),
        ProviderError::Read(e) => format!("response read failed: {e}"),
        ProviderError::Fatal(m) => m.clone(),
    }
}

fn retry_delay_for_error(err: &ProviderError, attempt: u32) -> Duration {
    if let ProviderError::Net(net) = err {
        if let ureq::Error::Status(429, resp) = net.as_ref() {
            if let Some(secs) = resp
                .header("Retry-After")
                .and_then(|v| v.trim().parse::<u64>().ok())
            {
                return Duration::from_secs(secs.clamp(1, 5));
            }
        }
    }
    Duration::from_millis(350 * (attempt as u64 + 1))
}

fn retry_transient<T, F>(mut op: F) -> Result<T, String>
where
    F: FnMut() -> Result<T, ProviderError>,
{
    const ATTEMPTS: u32 = 3;
    let mut last_err = String::new();
    for attempt in 0..ATTEMPTS {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) => {
                // A truncated body is worth another attempt; a parse or config
                // problem is not.
                let transient = match &e {
                    ProviderError::Net(n) => is_transient_net(n),
                    ProviderError::Read(_) => true,
                    ProviderError::Fatal(_) => false,
                };
                let delay = retry_delay_for_error(&e, attempt);
                last_err = describe_error(&e);
                if !transient || attempt + 1 == ATTEMPTS {
                    break;
                }
                std::thread::sleep(delay);
            }
        }
    }
    Err(last_err)
}

pub fn fetch_weather(cfg: &AppConfig) -> Result<WeatherSnapshot, String> {
    let agent = build_agent();
    if cfg.provider == ProviderKind::Qweather {
        if let Err(used) = qweather::check_quota_allowance(cfg.qweather.monthly_limit) {
            let mut snap = retry_transient(|| open_meteo::fetch(&agent, cfg))?;
            snap.provider_label = "Open-Meteo (Quota Guard)".to_string();
            if crate::alerts::can_dispatch_desktop_notifications()
                && qweather::claim_quota_notice_once()
            {
                let lang = crate::alerts::detect_system_lang();
                let notice = crate::alerts::WeatherAlert {
                    category: "quota".to_string(),
                    icon: "dialog-warning-symbolic".to_string(),
                    title: if lang == "en" {
                        "QWeather Monthly Quota Guard Active".to_string()
                    } else {
                        "和风天气月度防计费熔断已触发".to_string()
                    },
                    body: if lang == "en" {
                        format!(
                            "Reached {used}/{} requests this month; switched automatically to free Open-Meteo until next month.",
                            cfg.qweather.monthly_limit
                        )
                    } else {
                        format!(
                            "本月已调用 {used}/{} 次，已自动切回免费 Open-Meteo · NMC，次月 1 日自动恢复。",
                            cfg.qweather.monthly_limit
                        )
                    },
                    dedup_key: None,
                    critical: false,
                };
                let _ = crate::alerts::send_desktop_notification(&notice, lang);
            }
            return Ok(snap);
        }
    }
    retry_transient(|| match cfg.provider {
        ProviderKind::OpenMeteo => open_meteo::fetch(&agent, cfg),
        ProviderKind::Qweather => {
            if let Err(_used) = qweather::check_quota_allowance(cfg.qweather.monthly_limit) {
                return open_meteo::fetch(&agent, cfg).map(|mut s| {
                    s.provider_label = "Open-Meteo (Quota Guard)".to_string();
                    s
                });
            }
            qweather::fetch(&agent, cfg)
        }
    })
}

pub fn search_city(query: &str, lang: &str) -> Result<Vec<CityCandidate>, String> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let (om_res, nom_res) = std::thread::scope(|s| {
        let h_om = s.spawn(|| {
            let agent = build_agent();
            retry_transient(|| open_meteo::search_city(&agent, query, lang))
        });
        let h_nom = s.spawn(|| {
            let agent = build_nominatim_agent();
            // Single request without retries to respect Nominatim's 1 req/sec Usage Policy.
            nominatim::search_place(&agent, query, lang).map_err(|e| describe_error(&e))
        });
        let r_om = h_om
            .join()
            .unwrap_or_else(|_| Err("open-meteo search thread panicked".to_string()));
        let r_nom = h_nom
            .join()
            .unwrap_or_else(|_| Err("nominatim search thread panicked".to_string()));
        (r_om, r_nom)
    });

    match (om_res, nom_res) {
        (Ok(om), Ok(nom)) => Ok(nominatim::merge_candidates(query, om, nom)),
        (Ok(om), Err(_)) => Ok(om),
        (Err(_), Ok(nom)) if !nom.is_empty() => Ok(nom),
        (Err(e), _) => Err(e),
    }
}

pub fn auto_locate(lang: &str) -> Result<AutoLocateResult, String> {
    let agent = build_agent();
    match retry_transient(|| locate::query_ipip(&agent, lang)) {
        Ok(res) => Ok(res),
        Err(primary_err) => retry_transient(|| locate::query_ipwho(&agent, lang))
            .map_err(|fallback_err| format!("{primary_err}; fallback failed: {fallback_err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ureq::Error: From<io::Error>` is public and yields `ErrorKind::Io`,
    /// which is how a TLS-handshake EAGAIN actually reaches us.
    fn io_err(code: i32) -> ureq::Error {
        ureq::Error::from(std::io::Error::from_raw_os_error(code))
    }

    #[test]
    fn every_error_kind_has_an_explicit_verdict() {
        // Exhaustive by construction: a new ureq variant will not compile
        // until `kind_is_transient` classifies it.
        for (kind, want) in [
            (ureq::ErrorKind::Dns, true),
            (ureq::ErrorKind::ConnectionFailed, true),
            (ureq::ErrorKind::Io, true),
            (ureq::ErrorKind::ProxyConnect, false),
            (ureq::ErrorKind::ProxyUnauthorized, false),
            (ureq::ErrorKind::InvalidUrl, false),
            (ureq::ErrorKind::UnknownScheme, false),
            (ureq::ErrorKind::InsecureRequestHttpsOnly, false),
            (ureq::ErrorKind::TooManyRedirects, false),
            (ureq::ErrorKind::BadStatus, false),
            (ureq::ErrorKind::BadHeader, false),
            (ureq::ErrorKind::InvalidProxyUrl, false),
            (ureq::ErrorKind::HTTP, false),
        ] {
            assert_eq!(kind_is_transient(kind), want, "{kind:?}");
        }
    }

    #[test]
    fn handshake_stage_is_named() {
        // The exact message ureq produced in the journal on 2026-12-03.
        assert_eq!(
            classify_stage(Some("tls connection init failed")),
            "TLS handshake"
        );
        assert_eq!(classify_stage(Some("Connect error")), "TCP connect");
        assert_eq!(
            classify_stage(Some("resolve dns name 'api.open-meteo.com'")),
            "DNS lookup"
        );
        assert_eq!(classify_stage(None), "transport");
    }

    #[test]
    fn only_server_side_statuses_are_retried() {
        assert!(status_is_transient(429));
        assert!(status_is_transient(500));
        assert!(status_is_transient(503));
        assert!(!status_is_transient(400));
        assert!(!status_is_transient(401));
        assert!(!status_is_transient(404));
        assert!(!status_is_transient(422));
    }

    #[test]
    fn real_io_error_keeps_os_error_visible() {
        // EAGAIN (11) is what a SO_RCVTIMEO expiry during the TLS handshake
        // surfaces as on Linux.
        let d = describe_net(&io_err(11));
        assert!(d.contains("os error 11"), "got: {d}");
        assert!(is_transient_net(&io_err(11)));
    }

    #[test]
    fn retries_only_transient_then_stops() {
        let mut calls = 0;
        let out: Result<(), String> = retry_transient(|| {
            calls += 1;
            Err(ProviderError::Net(Box::new(io_err(11))))
        });
        assert!(out.is_err());
        assert_eq!(calls, 3, "transient error should use all 3 attempts");

        let mut calls = 0;
        let out: Result<(), String> = retry_transient(|| {
            calls += 1;
            Err(ProviderError::Fatal("bad config".into()))
        });
        assert!(out.is_err());
        assert_eq!(calls, 1, "deterministic error must fail fast");
    }

    #[test]
    fn fatal_error_is_not_retried() {
        let mut calls = 0;
        let out: Result<(), String> = retry_transient(|| {
            calls += 1;
            Err(ProviderError::Fatal(
                "QWeather API key is not configured".into(),
            ))
        });
        assert!(out.is_err());
        assert_eq!(calls, 1, "config error must fail fast");
        assert!(out.unwrap_err().contains("API key"));
    }

    #[test]
    fn body_read_error_is_retried() {
        let mut calls = 0;
        let out: Result<(), String> = retry_transient(|| {
            calls += 1;
            Err(ProviderError::Read(std::io::Error::from_raw_os_error(104)))
        });
        assert!(out.is_err());
        assert_eq!(calls, 3, "truncated body is worth retrying");
    }

    #[test]
    fn succeeds_after_transient_failure() {
        let mut calls = 0;
        let out = retry_transient(|| {
            calls += 1;
            if calls == 1 {
                Err(ProviderError::Net(Box::new(io_err(11))))
            } else {
                Ok(42)
            }
        });
        assert_eq!(out.unwrap(), 42);
        assert_eq!(calls, 2);
    }

    #[test]
    fn http_mock_retries_503_and_fails_fast_on_401() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        // 1. Server returns 503 on first attempt, then 200 OK on retry.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let n = hits_bg.fetch_add(1, Ordering::SeqCst);
                let resp = if n == 0 {
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbusy"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(2))
            .build();
        let url = format!("http://{addr}/test");
        let body = retry_transient(|| {
            let r = agent.get(&url).call()?;
            Ok(r.into_string()?)
        })
        .expect("503 followed by 200 must succeed");
        server.join().unwrap();
        assert_eq!(body, "ok");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // 2. Server returns 401 Unauthorized -> must NOT retry (exact 1 hit).
        let listener401 = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr401 = listener401.local_addr().unwrap();
        let hits401 = Arc::new(AtomicUsize::new(0));
        let hits401_bg = Arc::clone(&hits401);
        let server401 = std::thread::spawn(move || {
            let (mut stream, _) = listener401.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            hits401_bg.fetch_add(1, Ordering::SeqCst);
            let resp =
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndeny";
            let _ = stream.write_all(resp.as_bytes());
        });

        let url401 = format!("http://{addr401}/auth");
        let err = retry_transient(|| {
            let r = agent.get(&url401).call()?;
            Ok(r.into_string()?)
        })
        .unwrap_err();
        server401.join().unwrap();
        assert!(err.contains("401"), "err={err}");
        assert_eq!(hits401.load(Ordering::SeqCst), 1);
    }
}
