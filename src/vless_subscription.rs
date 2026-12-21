//! Strict import of VLESS profiles. This module does not fetch or connect to anything.
use base64::{engine::general_purpose, Engine};
use std::net::Ipv6Addr;
use url::Host;

pub const MAX_SUBSCRIPTION_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 2_048;
const MAX_ENDPOINTS: usize = 128;
const MAX_LINE_BYTES: usize = 4_096;
const MAX_LABEL_BYTES: usize = 240;

const BAD_FORMAT: &str = "Expected a VLESS link or a plain/Base64 list of VLESS links.";
const MALFORMED: &str = "A VLESS link is malformed.";
const UNSUPPORTED: &str = "[SUB-LINKS] В списке ссылок нет поддерживаемых профилей VLESS.";
const UNSUPPORTED_JSON: &str = "[SUB-JSON] В ответе JSON нет поддерживаемых профилей VLESS/TCP/REALITY.";
const TOO_LARGE: &str = "The VLESS subscription exceeds the import limit.";
const EMPTY: &str = "The VLESS subscription contains no servers.";

// Never derive Debug or serialize to UI payloads. Serde is for the encrypted store.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Endpoint {
    pub id: String,
    pub host: String,
    pub port: u16,
    pub label: String,
    pub transport: String,
    pub security: String,
    pub server_name: Option<String>,
    pub flow: Option<String>,
    pub path: Option<String>,
    pub host_header: Option<String>,
    #[serde(default)]
    pub reality: Option<Reality>,
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reality {
    pub key: String,
    pub short_id: String,
    pub fingerprint: String,
}

impl Endpoint {
    fn same_server(&self, other: &Self) -> bool {
        self.id == other.id
            && self.host == other.host
            && self.port == other.port
            && self.transport == other.transport
            && self.security == other.security
            && self.server_name == other.server_name
            && self.flow == other.flow
            && self.path == other.path
            && self.host_header == other.host_header
            && self.reality == other.reality
    }
}

pub struct Subscription {
    pub endpoints: Vec<Endpoint>,
    pub unsupported_count: usize,
}

#[allow(dead_code)]
pub fn parse_subscription(bytes: &[u8]) -> Result<Vec<Endpoint>, &'static str> {
    parse_subscription_with_summary(bytes).map(|result| result.endpoints)
}

/// Import a single link or a newline-delimited plain/Base64 list of links.
/// In a mixed subscription, valid supported profiles are returned in order and
/// unsupported profiles are counted. Invalid framing or malformed links fail
/// the import; unsupported security and transport settings never get dropped.
pub fn parse_subscription_with_summary(bytes: &[u8]) -> Result<Subscription, &'static str> {
    if bytes.len() > MAX_SUBSCRIPTION_BYTES {
        return Err(TOO_LARGE);
    }
    let text = text_payload(bytes)?;
    if text.trim_start().starts_with(['{', '[']) { return parse_xray_json(text); }
    if text.lines().any(|line| record(line).is_some_and(|s| s.contains("://"))) {
        return parse_list(text);
    }

    // Only try a single decoding layer. Accept the standard and URL-safe
    // alphabets, with or without padding and with ASCII line wrapping.
    let encoded: Vec<_> = text
        .bytes()
        .filter(|&b| !matches!(b, b' ' | b'\r' | b'\n' | b'\t'))
        .collect();
    if encoded.is_empty() || !text.lines().any(|line| record(line).is_some()) {
        return Err(EMPTY);
    }
    let decoded = [
        general_purpose::STANDARD,
        general_purpose::STANDARD_NO_PAD,
        general_purpose::URL_SAFE,
        general_purpose::URL_SAFE_NO_PAD,
    ]
    .iter()
    .find_map(|engine| engine.decode(&encoded).ok())
    .ok_or(BAD_FORMAT)?;
    let text = text_payload(&decoded)?;
    if text.trim_start().starts_with(['{', '[']) { parse_xray_json(text) } else { parse_list(text) }
}

fn text_payload(bytes: &[u8]) -> Result<&str, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| BAD_FORMAT)?;
    if text.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) {
        return Err(BAD_FORMAT);
    }
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

fn record(line: &str) -> Option<&str> {
    let line = line.trim_matches([' ', '\t']);
    (!line.is_empty() && !line.starts_with(['#', '!'])).then_some(line)
}

fn parse_list(text: &str) -> Result<Subscription, &'static str> {
    let mut endpoints: Vec<Endpoint> = Vec::new();
    let mut unsupported_count = 0;
    for (index, line) in text.lines().enumerate() {
        if index >= MAX_LINES || line.len() > MAX_LINE_BYTES {
            return Err(TOO_LARGE);
        }
        let Some(link) = record(line) else {
            continue;
        };
        let (scheme, tail) = link.split_once("://").ok_or(BAD_FORMAT)?;
        if tail.is_empty() {
            return Err(MALFORMED);
        }
        let endpoint = if scheme.eq_ignore_ascii_case("vless") {
            match parse_link(tail) {
                Ok(endpoint) => endpoint,
                Err(UNSUPPORTED) => {
                    unsupported_count += 1;
                    continue;
                }
                Err(error) => return Err(error),
            }
        } else if matches!(
            scheme.to_ascii_lowercase().as_str(),
            "vmess" | "trojan" | "ss" | "ssr" | "socks" | "socks5" | "hy2" | "hysteria2"
                | "tuic" | "wireguard"
        ) {
            unsupported_count += 1;
            continue;
        } else {
            // Arbitrary HTML, JSON, or URL lines are not subscription records.
            return Err(BAD_FORMAT);
        };
        if !endpoints.iter().any(|existing| existing.same_server(&endpoint)) {
            if endpoints.len() >= MAX_ENDPOINTS {
                return Err(TOO_LARGE);
            }
            endpoints.push(endpoint);
        }
    }
    if endpoints.is_empty() {
        return Err(if unsupported_count == 0 { EMPTY } else { UNSUPPORTED });
    }
    Ok(Subscription { endpoints, unsupported_count })
}

fn parse_link(tail: &str) -> Result<Endpoint, &'static str> {
    let (tail, label) = tail.split_once('#').unwrap_or((tail, ""));
    let label = decode_component(label)?;
    if label.len() > MAX_LABEL_BYTES
        || label.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(MALFORMED);
    }

    let (authority, query) = tail.split_once('?').unwrap_or((tail, ""));
    let (id, authority) = authority.split_once('@').ok_or(MALFORMED)?;
    if !is_uuid(id) {
        return Err(MALFORMED);
    }
    let (host, port) = parse_authority(authority, true)?;
    let port = port.ok_or(MALFORMED)?;

    let mut values = std::collections::BTreeMap::new();
    if !query.is_empty() {
        for field in query.split('&') {
            let (key, value) = field.split_once('=').ok_or(MALFORMED)?;
            // Names and enumerated values are case-sensitive. Unknown fields
            // may affect trust or transport; never fall back to another config.
            if !matches!(
                key,
                "type" | "security" | "encryption" | "sni" | "flow" | "path" | "host"
                    | "headerType" | "allowInsecure" | "pbk" | "sid" | "fp" | "spx"
            ) {
                return Err(UNSUPPORTED);
            }
            if value.chars().any(char::is_whitespace) {
                return Err(MALFORMED);
            }
            let value = decode_component(value)?;
            if values.insert(key, value).is_some() {
                return Err(MALFORMED);
            }
        }
    }

    let get = |key| values.get(key).map(String::as_str);
    // "encryption=none" applies to VLESS framing, not to the required TLS
    // layer. Explicitly false insecure flags are harmless; true is not.
    if !matches!(get("encryption"), None | Some("none"))
        || !matches!(get("headerType"), None | Some("none"))
        || !matches!(get("allowInsecure"), None | Some("0" | "false"))
    {
        return Err(UNSUPPORTED);
    }
    let transport = match get("type") {
        None | Some("tcp" | "raw") => "tcp",
        Some("ws") => "ws",
        _ => return Err(UNSUPPORTED),
    };
    let flow = match get("flow") {
        None | Some("") => None,
        Some("xtls-rprx-vision") if transport == "tcp" => Some("xtls-rprx-vision".into()),
        _ => return Err(UNSUPPORTED),
    };
    let (security, server_name, reality) = match get("security") {
        Some("tls") if ["pbk","sid","fp","spx"].iter().all(|key| get(key).is_none()) => {
            ("tls", get("sni").map(normalize_dns).transpose()?, None)
        }
        // XTLS share-link proposal #716. Xray retains all transport
        // authentication; do not convert unsupported profiles to TLS.
        Some("reality") if transport == "tcp" && matches!(get("spx"), None | Some("" | "/")) => {
            let name = normalize_dns(get("sni").unwrap_or(&host)).map_err(|_| UNSUPPORTED)?;
            if !name.contains('.') || matches!(host.as_str(), "0.0.0.0" | "::") {
                return Err(UNSUPPORTED);
            }
            let key = get("pbk").filter(|v| valid_reality_key(v)).ok_or(UNSUPPORTED)?;
            let fingerprint = get("fp").filter(|v| valid_reality_fingerprint(v)).ok_or(UNSUPPORTED)?;
            let short = get("sid").unwrap_or("");
            if !valid_reality_short_id(short) { return Err(UNSUPPORTED); }
            ("reality", Some(name), Some(Reality {
                key: key.to_owned(),
                short_id: short.to_ascii_lowercase(),
                fingerprint: fingerprint.to_owned(),
            }))
        }
        _ => return Err(UNSUPPORTED),
    };

    let (path, host_header) = if transport == "ws" {
        let path = get("path").unwrap_or("/");
        validate_ws_path(path)?;
        let host_header = get("host")
            .map(|authority| {
                let (host, port) = parse_authority(authority, false)?;
                let host = if host.contains(':') { format!("[{host}]") } else { host };
                Ok::<String, &'static str>(match port {
                    Some(port) => format!("{host}:{port}"),
                    None => host,
                })
            })
            .transpose()?;
        (Some(path.into()), host_header)
    } else {
        if get("path").is_some() || get("host").is_some() {
            return Err(UNSUPPORTED);
        }
        (None, None)
    };

    let label = label.trim();
    Ok(Endpoint {
        id: id.to_ascii_lowercase(),
        label: if label.is_empty() { host.clone() } else { label.into() },
        host,
        port,
        transport: transport.into(),
        security: security.into(),
        server_name,
        flow,
        path,
        host_header,
        reality,
    })
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
        && s.bytes().any(|b| !matches!(b, b'-' | b'0'))
}

fn parse_authority(authority: &str, required_port: bool) -> Result<(String, Option<u16>), &'static str> {
    let (host, port) = if let Some(tail) = authority.strip_prefix('[') {
        let (ip, rest) = tail.split_once(']').ok_or(MALFORMED)?;
        let ip: Ipv6Addr = ip.parse().map_err(|_| MALFORMED)?;
        let port = if rest.is_empty() { None } else { Some(rest.strip_prefix(':').ok_or(MALFORMED)?) };
        (ip.to_string(), port)
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        (normalize_host(host)?, port)
    };
    let port = match port {
        Some(s) if !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()) => {
            let number: u16 = s.parse().map_err(|_| MALFORMED)?;
            if number == 0 {
                return Err(MALFORMED);
            }
            Some(number)
        }
        None if !required_port => None,
        _ => return Err(MALFORMED),
    };
    Ok((host, port))
}

fn normalize_host(host: &str) -> Result<String, &'static str> {
    if host.is_empty()
        || host.len() > 253
        || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return Err(MALFORMED);
    }
    match Host::parse(host).map_err(|_| MALFORMED)? {
        Host::Ipv4(ip) if ip.to_string() == host => Ok(ip.to_string()),
        Host::Domain(domain)
            if domain.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
            }) =>
        {
            Ok(domain)
        }
        _ => Err(MALFORMED),
    }
}

fn normalize_dns(sni: &str) -> Result<String, &'static str> {
    // A TLS server name is a DNS name; the endpoint host itself may be any
    // canonical IP. An IP-only endpoint can leave SNI unspecified.
    let sni = normalize_host(sni)?;
    if sni.parse::<std::net::Ipv4Addr>().is_ok() {
        return Err(MALFORMED);
    }
    Ok(sni)
}

fn validate_ws_path(path: &str) -> Result<(), &'static str> {
    fn allowed(s: &str) -> bool {
        s.starts_with('/')
            && !s.starts_with("//")
            && s.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || b"/-._~!$&'()*+,;=:@%".contains(&b)
            })
    }
    // Xray interprets some query parameters in the path as configuration;
    // accept only an HTTP path, and reject controls/ambiguous path forms.
    if !allowed(path) || !allowed(&decode_component(path)?) {
        return Err(UNSUPPORTED);
    }
    Ok(())
}

fn decode_component(s: &str) -> Result<String, &'static str> {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let mut bytes = s.bytes();
    let mut result = Vec::with_capacity(s.len());
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hi = bytes.next().and_then(hex).ok_or(MALFORMED)?;
            let lo = bytes.next().and_then(hex).ok_or(MALFORMED)?;
            result.push(hi << 4 | lo);
        } else {
            result.push(b);
        }
    }
    String::from_utf8(result).map_err(|_| MALFORMED)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "12345678-9abc-4def-8abc-123456789abc";
    const TCP: &str = "vless://12345678-9ABC-4def-8abc-123456789abc@UK.example.test:443?security=tls&type=raw&flow=xtls-rprx-vision&encryption=none#London";
    const WS: &str = "vless://12345678-9abc-4def-8abc-123456789abc@[2001:0db8::1]:8443?type=ws&security=tls&path=%2Fedge%2Fwest&host=fr.example.test%3A8443&sni=edge.example.test#Paris%20%F0%9F%87%AB%F0%9F%87%B7";

    #[test]
    fn imports_single_tls_tcp_link() {
        let servers = parse_subscription(TCP.as_bytes()).unwrap();
        assert_eq!(servers.len(), 1);
        let x = &servers[0];
        assert_eq!(x.id, ID);
        assert_eq!(x.host, "uk.example.test");
        assert_eq!(x.port, 443);
        assert_eq!(x.transport, "tcp");
        assert_eq!(x.security, "tls");
        assert_eq!(x.label, "London");
        assert_eq!(x.flow.as_deref(), Some("xtls-rprx-vision"));
        assert!(x.server_name.is_none() && x.path.is_none() && x.host_header.is_none());
    }

    #[test]
    fn preserves_usable_tls_websocket_settings() {
        let servers = parse_subscription(WS.as_bytes()).unwrap();
        let x = &servers[0];
        assert_eq!(x.host, "2001:db8::1");
        assert_eq!(x.port, 8443);
        assert_eq!(x.transport, "ws");
        assert_eq!(x.security, "tls");
        assert_eq!(x.label, "Paris 🇫🇷");
        assert_eq!(x.path.as_deref(), Some("/edge/west"));
        assert_eq!(x.host_header.as_deref(), Some("fr.example.test:8443"));
        assert_eq!(x.server_name.as_deref(), Some("edge.example.test"));
    }

    #[test]
    fn imports_plain_and_wrapped_base64_in_order_without_duplicates() {
        let alternate = TCP.replace("#London", "#Ignored").replace("type=raw", "type=tcp");
        let body = format!("\u{feff} # ignored\r\n! comment\r\n\t{TCP}\r\n\r\n{WS}\r\n{alternate}\r\n");
        let expected = parse_subscription(body.as_bytes()).unwrap();
        assert_eq!(expected.len(), 2);
        assert_eq!((&*expected[0].label, &*expected[1].label), ("London", "Paris 🇫🇷"));
        for engine in [
            general_purpose::STANDARD,
            general_purpose::STANDARD_NO_PAD,
            general_purpose::URL_SAFE,
            general_purpose::URL_SAFE_NO_PAD,
        ] {
            let base64 = engine.encode(body.as_bytes());
            let wrapped = base64.as_bytes().chunks(60).map(|part| std::str::from_utf8(part).unwrap())
                .collect::<Vec<_>>().join("\r\n");
            assert!(parse_subscription(wrapped.as_bytes()).unwrap() == expected);
        }
    }

    #[test]
    fn never_adopts_an_unsupported_or_malformed_profile() {
        for query in [
            "type=tcp", "security=none", "security=reality", "security=xtls",
            "security=tls&type=grpc", "security=tls&type=xhttp", "security=tls&allowInsecure=1",
            "security=tls&allowInsecure=true", "security=tls&security=none", "security=tls&fp=chrome",
            "security=tls&encryption=unsupported", "security=tls&headerType=http",
            "security=tls&certificatePin=unknown", "security=tls&path=%2Fx", "security=tls&type=tcp&host=domain.test",
            "security=tls&type=ws&flow=xtls-rprx-vision", "security=tls&type=ws&path=%2Fws%3Fed%3D1",
            "security=tls&type=ws&path=%2F%252Ftest", "security=tls&type=ws&host=%250a",
        ] {
            let text = format!("vless://{ID}@other.example.test:443?{query}");
            assert!(parse_subscription(text.as_bytes()).is_err());
        }
    }

    #[test]
    fn counts_unsupported_profiles_without_discarding_usable_servers() {
        let unsupported = format!("vless://{ID}@other.example.test:443?security=none");
        let body = format!("{TCP}\nss://other-protocol\n{WS}\n{unsupported}\n");
        let parsed = parse_subscription_with_summary(body.as_bytes()).unwrap();
        assert_eq!(parsed.unsupported_count, 2);
        assert_eq!(parsed.endpoints.len(), 2);
        assert_eq!(parsed.endpoints[0].label, "London");
        assert_eq!(parsed.endpoints[1].label, "Paris 🇫🇷");
        assert_eq!(parse_subscription_with_summary(unsupported.as_bytes()).err(), Some(UNSUPPORTED));
        let corrupt = format!("{TCP}\n<html>error</html>");
        assert_eq!(parse_subscription_with_summary(corrupt.as_bytes()).err(), Some(BAD_FORMAT));
        let malformed = format!("{TCP}\nvless://bad-id@host.test:443?security=tls");
        assert_eq!(parse_subscription_with_summary(malformed.as_bytes()).err(), Some(MALFORMED));
    }

    #[test]
    fn validates_authority_query_and_fragment() {
        for authority in [
            "127.1:443", "0x7f000001:443", "-invalid.test:443", "host.test.:443",
            "host.test:0", "host.test:65536", "host.test", "host.test:+443", "host.test:044300",
            "host.test:443/", "@host.test:443", "user:password@host.test:443",
            "bad%2ehost.test:443", "[2001:db8::1%25zone]:443", "2001:db8::1:443",
        ] {
            let link = format!("vless://{ID}@{authority}?security=tls");
            assert!(parse_subscription(link.as_bytes()).is_err());
        }
        for label in ["foo%00bar", "%ff", "%2", "%E2%80%AEbad"] {
            let link = format!("vless://{ID}@host.test:443?security=tls#{label}");
            assert!(parse_subscription(link.as_bytes()).is_err());
        }
        let link = format!("vless://{ID}@host.test:443?security=tls&type=ws&allowInsecure=0");
        let servers = parse_subscription(link.as_bytes()).unwrap();
        assert_eq!(servers[0].label, "host.test");
        assert_eq!(servers[0].path.as_deref(), Some("/"));
    }

    #[test]
    fn enforces_input_limits_and_only_one_decode_layer() {
        let empty = parse_subscription(b"# comment\n").err();
        assert_eq!(empty, Some(EMPTY));
        assert_eq!(parse_subscription(&vec![b'a'; MAX_SUBSCRIPTION_BYTES + 1]).err(), Some(TOO_LARGE));
        let long = format!("{TCP}{}", "a".repeat(MAX_LINE_BYTES));
        assert_eq!(parse_subscription(long.as_bytes()).err(), Some(TOO_LARGE));
        let many = (0..=MAX_ENDPOINTS).map(|i| format!("vless://{ID}@host.test:{}?security=tls", 1000+i))
            .collect::<Vec<_>>().join("\n");
        assert_eq!(parse_subscription(many.as_bytes()).err(), Some(TOO_LARGE));
        let comments = format!("{TCP}\n{}", "# comment\n".repeat(MAX_LINES));
        assert_eq!(parse_subscription(comments.as_bytes()).err(), Some(TOO_LARGE));
        let encoded_twice = general_purpose::STANDARD.encode(general_purpose::STANDARD.encode(TCP));
        assert!(parse_subscription(encoded_twice.as_bytes()).is_err());
    }
}

/// Only extract standalone outbound endpoint fields. Inbounds, scripts,
/// process settings, DNS, paths, logging and provider routing never execute.
fn parse_xray_json(text: &str) -> Result<Subscription, &'static str> {
    use serde_json::Value;
    let payload: Value = serde_json::from_str(text).map_err(|_| BAD_FORMAT)?;
    let records = match &payload {
        Value::Array(a) => a.as_slice(),
        Value::Object(_) => std::slice::from_ref(&payload),
        _ => return Err(BAD_FORMAT),
    };
    if records.len() > MAX_ENDPOINTS { return Err(TOO_LARGE); }
    let mut endpoints: Vec<Endpoint> = Vec::new();
    let mut unsupported_count = 0;
    for (i, row) in records.iter().enumerate() {
        let Some(outbounds) = row["outbounds"].as_array() else {
            unsupported_count += 1;
            continue;
        };
        if outbounds.len() > MAX_ENDPOINTS { return Err(TOO_LARGE); }
        let label = row["remarks"].as_str().filter(|s|s.len() <= MAX_LABEL_BYTES
            && !s.chars().any(|c|c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')))
            .filter(|s|!s.trim().is_empty()).map(str::to_owned);
        let count = outbounds.iter().filter(|v|v["protocol"] == "vless").count();
        if count == 0 { unsupported_count += 1; }
        for (j, outbound) in outbounds.iter().filter(|v|v["protocol"] == "vless").enumerate() {
            let name = label.as_deref().map_or_else(|| format!("Локация {}",i+1),str::to_owned);
            let name = if count > 1 { format!("{name} · {}",j+1) } else { name };
            let Some(endpoint) = parse_reality_outbound(outbound, name) else {
                unsupported_count += 1;
                continue;
            };
            if !endpoints.iter().any(|e|e.same_server(&endpoint)) {
                if endpoints.len() >= MAX_ENDPOINTS { return Err(TOO_LARGE); }
                endpoints.push(endpoint);
            }
        }
    }
    if endpoints.is_empty() { return Err(UNSUPPORTED_JSON); }
    Ok(Subscription { endpoints, unsupported_count })
}

fn parse_reality_outbound(out: &serde_json::Value, label: String) -> Option<Endpoint> {
    if !out["proxySettings"].is_null() || !out["sendThrough"].is_null()
        || out["mux"]["enabled"] == true { return None; }
    let stream = out.get("streamSettings")?;
    if stream["security"] != "reality" || !stream["sockopt"].is_null()
        || !matches!(stream["network"].as_str(),Some("raw"|"tcp")|None)
        || ["rawSettings","tcpSettings"].iter().any(|k|
            !stream[*k]["header"]["type"].is_null() && stream[*k]["header"]["type"] != "none")
    { return None; }
    let settings = out.get("settings")?;
    let (server, user) = if let Some(servers) = settings["vnext"].as_array() {
        if servers.len() != 1 { return None; }
        let server = &servers[0];
        let users = server["users"].as_array()?;
        if users.len() != 1 { return None; }
        (server,&users[0])
    } else { (settings,settings) };
    let entry = server["address"].as_str()?;
    let host = entry.trim_start_matches('[').trim_end_matches(']').parse::<Ipv6Addr>().ok()
        .map(|s|s.to_string()).or_else(||normalize_host(entry).ok())?;
    if matches!(host.as_str(),"0.0.0.0"|"::") { return None; }
    let port = u16::try_from(server["port"].as_u64()?).ok().filter(|p|*p != 0)?;
    let id = user["id"].as_str().filter(|s|is_uuid(s))?.to_ascii_lowercase();
    if !matches!(user["encryption"].as_str(),None|Some("none")) { return None; }
    let flow = match user["flow"].as_str() {
        None|Some("") => None,
        Some("xtls-rprx-vision") => Some("xtls-rprx-vision".to_owned()),
        _ => return None,
    };
    let r = stream["realitySettings"].as_object()?;
    // Do not ignore unknown security fields or copy locally executable configuration.
    if r.keys().any(|k|!matches!(k.as_str(),"show"|"serverName"|"fingerprint"|"publicKey"|"password"|"shortId"|"spiderX")) {
        return None;
    }
    let get = |key| r.get(key).and_then(|v|v.as_str());
    let server_name = normalize_dns(get("serverName")?).ok().filter(|s|s.contains('.'))?;
    let key = get("password").or_else(||get("publicKey"))?;
    if get("publicKey").is_some_and(|v|v!=key) || !valid_reality_key(key) { return None; }
    let short = get("shortId").unwrap_or("");
    if !valid_reality_short_id(short) { return None; }
    let fingerprint = get("fingerprint")?;
    if !valid_reality_fingerprint(fingerprint) || !matches!(get("spiderX"),None|Some(""|"/")) { return None; }
    Some(Endpoint {
        id,host,port,label,transport:"tcp".into(),security:"reality".into(),
        server_name:Some(server_name),flow,path:None,host_header:None,
        reality:Some(Reality {key:key.to_owned(),short_id:short.to_ascii_lowercase(),fingerprint:fingerprint.to_owned()}),
    })
}

pub(crate) fn valid_reality_key(key: &str) -> bool {
    key.len()==43 && general_purpose::URL_SAFE_NO_PAD.decode(key)
        .is_ok_and(|bytes|bytes.len()==32 && bytes.iter().any(|x|*x!=0))
}
pub(crate) fn valid_reality_short_id(id: &str) -> bool {
    id.len() <= 16 && id.len()%2 == 0 && id.bytes().all(|b|b.is_ascii_hexdigit())
}
pub(crate) fn valid_reality_fingerprint(s: &str) -> bool {
    matches!(s,"chrome"|"firefox"|"safari"|"edge"|"ios"|"android"|"qq"|"360")
}

#[cfg(test)]
mod xray_json_tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture(name: &str, legacy: bool) -> Value {
        let user=json!({"id":"00000000-0000-4000-8000-000000000001","encryption":"none","flow":"xtls-rprx-vision"});
        let mut settings=if legacy { json!({"vnext":[{"address":"tunnel.example.test","port":443,"users":[user]}]}) } else { user };
        if !legacy { settings["address"]=json!("tunnel.example.test");settings["port"]=json!(444); }
        json!({"remarks":name,"inbounds":[{"listen":"0.0.0.0","port":3456}],
            "dns":{"servers":["trap.invalid"]},"outbounds":[
            {"protocol":"vless","settings":settings,"streamSettings":{
              "network":"tcp","security":"reality","realitySettings":{"serverName":"server.example.test",
                "publicKey":general_purpose::URL_SAFE_NO_PAD.encode([3u8;32]),"shortId":"ab12","fingerprint":"chrome","spiderX":"/"}}},
            {"protocol":"freedom"}
        ]})
    }
    #[test]
    fn imports_json_and_base64_with_multiple_locations_and_own_local_config() {
        let inputs=json!([fixture("Польша",true),fixture("Германия",false)]);
        let encoded=general_purpose::STANDARD.encode(inputs.to_string());
        for body in [inputs.to_string(),encoded] {
            let v=parse_subscription_with_summary(body.as_bytes()).unwrap();
            assert_eq!(v.endpoints.iter().map(|e|e.label.as_str()).collect::<Vec<_>>(),["Польша","Германия"]);
            assert_eq!(v.unsupported_count,0);
            let config=crate::vless_core::make_config(&v.endpoints[0],48561,crate::vless_core::RouteMode::AllTunnel,&[]).unwrap();
            assert_eq!(config["inbounds"][0]["listen"],"127.0.0.1");
            assert_eq!(config["outbounds"][0]["streamSettings"]["security"],"reality");
            assert_eq!(config["outbounds"][0]["streamSettings"]["realitySettings"]["password"], general_purpose::URL_SAFE_NO_PAD.encode([3u8;32]));
            assert!(config.get("dns").is_none());
        }
    }
    #[test]
    fn imports_multiple_standalone_outbounds_without_short_ids() {
        let row = multiserver_fixture();
        let endpoints = parse_subscription(row.to_string().as_bytes()).unwrap();
        assert_eq!(endpoints.len(), 2);
        for (i, endpoint) in endpoints.iter().enumerate() {
            assert_eq!(endpoint.label, format!("Test region · {}", i + 1));
            assert_eq!(endpoint.reality.as_ref().unwrap().short_id, "");
            let config = crate::vless_core::make_config(endpoint, 48561,
                crate::vless_core::RouteMode::AllTunnel, &[]).unwrap();
            assert!(config.get("observatory").is_none());
            assert!(config.get("dns").is_none());
            assert!(config["routing"].get("balancers").is_none());
        }
    }

    fn multiserver_fixture() -> Value {
        let mut row = fixture("Test region", true);
        let mut primary = row["outbounds"][0].clone();
        let stream = &mut primary["streamSettings"];
        stream["realitySettings"].as_object_mut().unwrap().remove("shortId");
        stream["realitySettings"]["fingerprint"] = json!("firefox");
        stream["tcpSettings"] = json!({});
        primary["tag"] = json!("primary");
        let mut backup = primary.clone();
        backup["tag"] = json!("backup");
        backup["settings"]["vnext"][0]["address"] = json!("backup.example.test");
        row["observatory"] = json!({"subjectSelector":["primary"],"probeURL":"https://probe.example.test/"});
        row["routing"] = json!({"balancers":[{"tag":"provider","fallbackTag":"backup","selector":["primary"]}]});
        row["outbounds"] = json!([primary,backup,{"protocol":"freedom"},{"protocol":"blackhole"}]);
        row
    }

    fn reality_link() -> String {
        let key = general_purpose::URL_SAFE_NO_PAD.encode([3u8;32]);
        format!("vless://00000000-0000-4000-8000-000000000001@edge.example.test:443?security=reality&type=tcp&encryption=none&flow=xtls-rprx-vision&pbk={key}&fp=firefox#Test")
    }

    #[test]
    fn imports_plain_and_base64_reality_links_with_same_auth_requirements() {
        let first = reality_link();
        let second = first.replace("edge.example.test", "backup.example.test").replace("#Test", "&sni=sni.example.test&sid=AB12&spx=%2F#Backup");
        let body = format!("{first}\n{second}");
        for payload in [body.clone(), general_purpose::STANDARD.encode(&body)] {
            let rows = parse_subscription(payload.as_bytes()).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].label, "Test");
            assert_eq!(rows[0].server_name.as_deref(), Some("edge.example.test"));
            assert_eq!(rows[0].reality.as_ref().unwrap().short_id, "");
            assert_eq!(rows[1].server_name.as_deref(), Some("sni.example.test"));
            assert_eq!(rows[1].reality.as_ref().unwrap().short_id, "ab12");
        }
        for suffix in ["allowInsecure=1", "sid=zz", "spx=%2Fcustom", "fp=firefox", "pqv=unknown",
            "host=sni.example.test", "sni=", "headerType=http"] {
            let text = first.replace("#Test", &format!("&{suffix}#Test"));
            assert!(parse_subscription(text.as_bytes()).is_err());
        }
        for (from,to) in [("&fp=firefox", ""), ("type=tcp","type=ws"),
            ("security=reality","security=tls"), ("pbk=", "unknown=")] {
            assert!(parse_subscription(first.replace(from,to).as_bytes()).is_err());
        }
    }

    #[test]
    fn checks_generated_config_with_official_core_when_available() {
        use std::{io::Write, process::{Command, Stdio}};
        let Some(exe) = std::env::var_os("VERTUNE_TEST_XRAY") else { return; };
        for body in [multiserver_fixture().to_string(), reality_link()] {
            let endpoint=parse_subscription(body.as_bytes()).unwrap().pop().unwrap();
            let config=crate::vless_core::make_config(&endpoint,48561,crate::vless_core::RouteMode::AllTunnel,&[]).unwrap();
            let mut child=Command::new(&exe).args(["run","-test","-config","stdin:","-format","json"])
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(config.to_string().as_bytes()).unwrap();
            assert!(child.wait().unwrap().success(), "bundled core should accept the generated synthetic config");
        }
    }

    #[test]
    fn never_imports_reality_that_uses_unknown_security_or_chained_proxy() {
        for field in ["allowInsecure","masterKeyLog","privateKey","mldsa65Verify"] {
            let mut item=fixture("example",true);
            item["outbounds"][0]["streamSettings"]["realitySettings"][field]=json!("unsupported");
            assert_eq!(parse_subscription(item.to_string().as_bytes()).err(),Some(UNSUPPORTED_JSON));
        }
        let mut item=fixture("example",true);
        item["outbounds"][0]["proxySettings"]=json!({"tag":"another"});
        assert_eq!(parse_subscription(item.to_string().as_bytes()).err(),Some(UNSUPPORTED_JSON));
    }
}
