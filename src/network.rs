use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, ClientBuilder, Proxy, Response};
use std::{borrow::Cow, collections::HashSet, sync::OnceLock, time::Duration};
use url::Url;

pub fn client() -> Client {
    client_with_proxy(None)
}

/// Preserve the default networking behavior unless a Vertune proxy is active.
pub fn client_with_proxy(port: Option<u16>) -> Client {
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(40));
    with_loopback_proxy(builder, port).build().expect("TLS")
}

pub(crate) fn with_loopback_proxy(builder: ClientBuilder, port: Option<u16>) -> ClientBuilder {
    match port {
        None => builder,
        Some(port) => {
            // Use one explicit HTTP proxy for HTTP and HTTPS. Keep the system
            // proxy and NO_PROXY rules out of this browser-owned route.
            let proxy = Proxy::all(format!("http://127.0.0.1:{port}"))
                .expect("loopback proxy address")
                .no_proxy(None);
            builder.no_proxy().proxy(proxy)
        }
    }
}
pub fn web(s: &str) -> bool {
    Url::parse(s).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
    })
}
async fn limited(mut r: Response, max: usize) -> Option<Vec<u8>> {
    if !r.status().is_success() {
        return None;
    }
    let mut data = Vec::new();
    while let Some(part) = r.chunk().await.ok()? {
        if data.len() + part.len() > max {
            return None;
        }
        data.extend_from_slice(&part);
    }
    Some(data)
}
pub async fn favicon(c: Client, site: String) -> Option<String> {
    let u = Url::parse(&site).ok()?;
    if !web(&site) || u.scheme() != "https" {
        return None;
    }
    let r = c
        .get(u.join("/favicon.ico").ok()?)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    let bytes = limited(r, 96 * 1024).await?;
    let format = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        "x-icon"
    } else {
        return None;
    };
    Some(format!(
        "data:image/{format};base64,{}",
        STANDARD.encode(bytes)
    ))
}

const ADDITIONAL_AD_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "ads.yahoo.com",
    "ads-twitter.com",
    "adnxs.com",
    "adsrvr.org",
    "adform.net",
    "adsystem.com",
    "amazon-adsystem.com",
    "ads.pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "adfox.ru",
    "an.yandex.ru",
    "yandexadexchange.net",
    "ads.vk.com",
    "ad.mail.ru",
    "smartadserver.com",
    "moatads.com",
    "advertising.com",
    "scorecardresearch.com",
    "adroll.com",
    "media.net",
    "teads.tv",
    "casalemedia.com",
    "ad.doubleclick.net",
    "pubads.g.doubleclick.net",
    "ads.linkedin.com",
    "ads.reddit.com",
    "ads-api.twitter.com",
    "adserver.com",
    "ads.tiktok.com",
    "adservice.google.ru",
];

// The unmodified, pinned third-party snapshot and attribution ship together.
const ADAWAY: &str = include_str!("../licenses/AdAway-hosts.txt");
const MAX_SNAPSHOT_BYTES: usize = 512 * 1024;
const MAX_ADAWAY_HOSTS: usize = 16_384;
static ADAWAY_DOMAINS: OnceLock<HashSet<&'static str>> = OnceLock::new();

fn valid_host(host: &str) -> bool {
    if host.len() > 253 || !host.is_ascii() || !host.contains('.') {
        return false;
    }
    let Some(tld) = host.rsplit('.').next() else { return false };
    if tld.len() < 2 || !tld.as_bytes()[0].is_ascii_alphabetic()
        || matches!(tld, "localhost" | "local" | "test" | "invalid" | "example")
    {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    })
}

fn parse_blocklist(snapshot: &str) -> HashSet<&str> {
    let mut blocked = HashSet::new();
    if snapshot.len() > MAX_SNAPSHOT_BYTES {
        return blocked;
    }
    for line in snapshot.lines() {
        let mut fields = line.split('#').next().unwrap_or("").split_ascii_whitespace();
        if !matches!(fields.next(), Some("127.0.0.1" | "0.0.0.0" | "::1" | "::")) {
            continue;
        }
        for host in fields {
            let host = host.strip_suffix('.').unwrap_or(host);
            if valid_host(host) {
                blocked.insert(host);
                if blocked.len() >= MAX_ADAWAY_HOSTS {
                    return blocked;
                }
            }
        }
    }
    blocked
}

pub fn ad(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    let canonical = if host.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(host.to_ascii_lowercase())
    } else {
        Cow::Borrowed(host)
    };
    if !valid_host(&canonical) {
        return false;
    }
    let adaway = ADAWAY_DOMAINS.get_or_init(|| parse_blocklist(ADAWAY));
    let mut remaining = canonical.as_ref();
    loop {
        if adaway.contains(remaining) || ADDITIONAL_AD_DOMAINS.contains(&remaining) {
            return true;
        }
        let Some((_, rest)) = remaining.split_once('.') else { return false };
        if !rest.contains('.') {
            return false;
        }
        remaining = rest;
    }
}


/// Match only the explicitly enumerated network request endpoint. Keep this
/// separate from host-wide rules supplied by the existing AdAway snapshot.
fn telemetry_endpoint(host: &str, path: &str) -> bool {
    match host {
        "static.cloudflareinsights.com" => path == "/beacon.min.js",
        "va.vercel-scripts.com" => path == "/v1/script.js",
        "c.go-mpulse.net" => path.starts_with("/boomerang/"),
        "www.fastly-insights.com" => path == "/insights.js",
        "cdn.quantummetric.com" => path == "/qtm.js",
        "lux.speedcurve.com" => path == "/lux.js",
        "browser-intake-datadoghq.com" => path == "/api/v2/rum",
        "js-agent.newrelic.com" => path == "/nr-loader.min.js",
        _ => false,
    }
}

/// Apply domain rules and a small set of explicit HTTP(S) telemetry routes.
/// URL hosts are canonical lowercase from the URL parser; one final DNS dot
/// is immaterial. Paths are matched as parsed, not case-folded or decoded.
pub fn ad_request(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    let exact = host.strip_suffix('.').unwrap_or(host);
    telemetry_endpoint(exact, url.path()) || ad(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_domains_and_safe_suffixes() {
        for host in ["ad.doubleclick.net", "ADFOX.RU.", "an.yandex.ru", "ads.vk.com",
            "api.amplitude.com", "metrics.api.amplitude.com", "s2s.adjust.com"] {
            assert!(ad(host), "{host}");
        }
        for host in ["example.org", "www.wikipedia.org", "www.yandex.ru", "www.google.com",
            "notadfox.ru", "adfox.ru.example.com", "http://adfox.ru", "localhost",
            "127.0.0.1", "api.amplitude.com:80", "..adfox.ru", "adfox.ru..", " api.amplitude.com"] {
            assert!(!ad(host), "{host}");
        }
    }

    #[test]
    fn snapshot_bounds_and_sinks_are_enforced() {
        let parsed = parse_blocklist(concat!(
            "8.8.8.8 non-sink.test.com\n",
            "::1 localhost\n",
            "127.0.0.1 local.localhost *.wild.com single com .malformed.com 192.0.2.1\n",
            "0.0.0.0 good.net good.org # fake.net\n",
            "127.0.0.1 good.net\n",
            ":: other.org\n",
        ));
        assert_eq!(parsed, HashSet::from(["good.net", "good.org", "other.org"]));
        assert!(parse_blocklist(&" ".repeat(MAX_SNAPSHOT_BYTES + 1)).is_empty());
        let domains = (0..20_000).map(|i| format!("127.0.0.1 d{i}.x.io\n")).collect::<String>();
        assert_eq!(parse_blocklist(&domains).len(), MAX_ADAWAY_HOSTS);
        let installed = parse_blocklist(ADAWAY);
        assert!(installed.len() > 1_000 && installed.len() < MAX_ADAWAY_HOSTS);
    }

    #[test]
    fn known_telemetry_endpoints_and_query_parameters() {
        let routes = [
            ("static.cloudflareinsights.com", "/beacon.min.js"),
            ("va.vercel-scripts.com", "/v1/script.js"),
            ("c.go-mpulse.net", "/boomerang/library.js"),
            ("www.fastly-insights.com", "/insights.js"),
            ("cdn.quantummetric.com", "/qtm.js"),
            ("lux.speedcurve.com", "/lux.js"),
            ("browser-intake-datadoghq.com", "/api/v2/rum"),
            ("js-agent.newrelic.com", "/nr-loader.min.js"),
        ];
        for (host, path) in routes {
            assert!(telemetry_endpoint(host, path));
            assert!(ad_request(&Url::parse(&format!("https://{host}{path}?test=1")).unwrap()));
            assert!(!telemetry_endpoint(&format!("{host}.example.org"), path));
            assert!(!telemetry_endpoint(&format!("not-{host}"), path));
        }
        assert!(ad_request(&Url::parse("http://VA.VERCEL-SCRIPTS.COM./v1/script.js").unwrap()));
        assert!(ad_request(&Url::parse("https://ad.doubleclick.net/banner.jpg").unwrap()));
        for site in [
            "https://va.vercel-scripts.com/v1/script.js.backup",
            "https://va.vercel-scripts.com/v1/Script.js",
            "https://va.vercel-scripts.com/v1/script.js/extra",
            "https://www.fastly-insights.com/contact",
            "https://lux.speedcurve.com/account/lux.js",
            "https://browser-intake-datadoghq.com/api/v2/rumblings",
            "https://foo.va.vercel-scripts.com/v1/script.js",
            "https://va.vercel-scripts.com.example.org/v1/script.js",
            "https://sendgrid.com/",
            "https://ebay.co.jp/",
            "https://cookielaw.org/",
            "https://example.org/sgtm-probe",
            "ftp://va.vercel-scripts.com/v1/script.js",
        ] {
            assert!(!ad_request(&Url::parse(site).unwrap()), "{site}");
        }
        // Known AdAway hosts may already be blocked host-wide. Test the new
        // narrow matcher directly rather than pretending that list is absent.
        assert!(!telemetry_endpoint("c.go-mpulse.net", "/boomerangx/item"));
        assert!(!telemetry_endpoint("c.go-mpulse.net", "/BOOMERANG/item"));
        assert!(!telemetry_endpoint("c.go-mpulse.net", "/boomerang"));
        assert!(!telemetry_endpoint("cdn.quantummetric.com", "/help"));
    }
}

#[cfg(test)]
pub(crate) mod proxy_tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, ErrorKind, Write},
        net::TcpListener,
        thread::{self, JoinHandle},
        time::Instant,
    };

    pub(crate) fn recording_proxy(
        count: usize,
        response: &'static [u8],
    ) -> (u16, JoinHandle<Vec<String>>) {
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = proxy.local_addr().unwrap().port();
        proxy.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
            (0..count)
                .map(|_| {
                    let until = Instant::now() + Duration::from_secs(8);
                    let stream = loop {
                        match proxy.accept() {
                            Ok((stream, _)) => break stream,
                            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < until => {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(e) => panic!("missing local proxy request: {e}"),
                        }
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut reader = BufReader::new(stream);
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                            break;
                        }
                    }
                    reader.into_inner().write_all(response).unwrap();
                    request.trim_end().to_owned()
                })
                .collect()
        });
        (port, worker)
    }

    pub(crate) fn assert_no_direct_connection(origin: &TcpListener) {
        origin.set_nonblocking(true).unwrap();
        assert!(
            matches!(origin.accept(), Err(e) if e.kind() == ErrorKind::WouldBlock),
            "connected to the origin instead of using the configured proxy"
        );
    }

    #[test]
    fn loopback_proxy_gets_connect_and_never_falls_back_to_origin() {
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = origin.local_addr().unwrap();
        let url = format!("https://{address}/");
        let (port, requests) = recording_proxy(
            1,
            b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = client_with_proxy(Some(port));
        runtime.block_on(async {
            let request = || client.get(&url).timeout(Duration::from_secs(5)).send();
            assert!(request().await.is_err(), "proxy must reject the tunnel");
            assert_eq!(requests.join().unwrap(), [format!("CONNECT {address} HTTP/1.1")]);
            assert!(request().await.is_err(), "proxy is no longer listening");
        });
        assert_no_direct_connection(&origin);
    }
}
