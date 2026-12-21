use base64::{engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD}, Engine};
use reqwest::{header::HeaderValue, RequestBuilder};
use url::Url;

pub const NEED_ID: &str = "Провайдер запросил идентификатор устройства (HWID). Включите отправку ID и повторите импорт.";
pub const ID_REJECTED: &str = "Провайдер не выдал серверы после отправки ID Vertune. Проверьте лимит устройств или уточните требования провайдера.";
const BAD_ID: &str = "Не удалось подготовить идентификатор Vertune.";

pub fn https_origin(input: &str) -> Option<String> {
    let url = Url::parse(input).ok()?;
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty()
        || url.password().is_some() || url.fragment().is_some()
    {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

#[cfg(windows)]
pub fn new_id() -> Result<String, &'static str> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, data: *mut u8, size: u32, flags: u32) -> i32;
    }
    let mut b = [0u8; 16];
    if unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), 16, 2) } < 0 {
        return Err(BAD_ID);
    }
    Ok(uuid_from_bytes(b))
}

#[cfg(any(windows, test))]
fn uuid_from_bytes(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let s = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

pub fn request(builder: RequestBuilder, id: Option<&str>) -> Result<RequestBuilder, &'static str> {
    // Express supported representations without imitating another app or
    // rewriting the subscription URL. Some servers ignore content negotiation.
    let builder = builder.header(reqwest::header::ACCEPT, "application/json, text/plain;q=0.9, */*;q=0.1");
    let Some(id) = id else { return Ok(builder) };
    if id.len() != 36 || !id.bytes().enumerate().all(|(i,b)|
        if matches!(i, 8|13|18|23) { b == b'-' } else { b.is_ascii_hexdigit() })
    {
        return Err(BAD_ID);
    }
    let mut value = HeaderValue::from_str(id).map_err(|_| BAD_ID)?;
    value.set_sensitive(true);
    Ok(builder.header("x-hwid", value).header("x-device-os", "Windows"))
}

// Keep protocol codes, never the URL, response body or transport error text.
pub fn http_error(status: u16) -> &'static str {
    match status {
        301 | 302 | 303 | 307 | 308 => "[SUB-REDIRECT] Сервер перенаправил запрос. Vertune не пересылает ID на другой адрес.",
        401 => "[SUB-401] Сервер запросил авторизацию. Проверьте доступ к подписке.",
        403 => "[SUB-403] Сервер отказал в доступе. Проверьте подписку или регистрацию устройства.",
        404 => "[SUB-404] Сервер не нашёл эту подписку.",
        410 => "[SUB-410] Сервер сообщил, что подписка удалена.",
        429 => "[SUB-429] Сервер просит подождать перед повторным запросом.",
        500..=599 => "[SUB-5XX] Ошибка на сервере подписки.",
        _ => "[SUB-HTTP] Сервер не выдал подписку.",
    }
}

pub fn is_device_placeholder(bytes: &[u8], announcement: Option<&str>) -> bool {
    if bytes.len() > crate::vless_subscription::MAX_SUBSCRIPTION_BYTES { return false; }
    let Ok(s) = std::str::from_utf8(bytes) else { return false; };
    let decoded;
    let body = if s.lines().any(|l| l.trim_start().starts_with("vless://")) { s } else {
        let compact: String = s.trim_start_matches('\u{feff}').chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let data = [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD].iter()
            .find_map(|e|e.decode(&compact).ok()).and_then(|b|String::from_utf8(b).ok());
        let Some(data) = data else { return false; };
        decoded = data;
        &decoded
    };
    let mut items = body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let Some(one) = items.next().and_then(|s|Url::parse(s).ok()) else { return false; };
    // Only a lone invalid server is treated as the provider's registration response.
    if items.next().is_some() || one.scheme() != "vless" || one.host_str() != Some("0.0.0.0") || one.port() != Some(1) { return false; }
    fn marker(s: &str) -> bool { s.to_ascii_lowercase().contains("hwid") }
    marker(one.fragment().unwrap_or("")) || announcement.is_some_and(|s| {
        marker(s) || s.strip_prefix("base64:").and_then(|v|STANDARD.decode(v).ok())
            .and_then(|d|String::from_utf8(d).ok()).is_some_and(|d|marker(&d))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read,Write},net::TcpListener,time::Duration};
    const FIXTURE: &str = "vless://00000000-0000-4000-8000-000000000001@0.0.0.0:1#HWID%20required";
    #[test]
    fn recognizes_only_lone_hwid_stub_in_plain_or_base64() {
        assert!(is_device_placeholder(FIXTURE.as_bytes(),None));
        assert!(is_device_placeholder(STANDARD.encode(FIXTURE).as_bytes(),None));
        assert!(!is_device_placeholder(format!("{FIXTURE}\nvless://fixture@test.invalid:443").as_bytes(),None));
        assert!(!is_device_placeholder(FIXTURE.replace("HWID","Error").as_bytes(),None));
        assert_eq!(https_origin("https://sub.example.test/path/key").as_deref(),Some("https://sub.example.test"));
        assert!(https_origin("https://user@sub.example.test/").is_none());
    }
    #[test]
    fn externally_visible_headers_only_with_opt_in_and_no_redirect() {
        for send in [false,true] {
            let socket = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = socket.local_addr().unwrap();
            let worker = std::thread::spawn(move || {
                let (mut client,_) = socket.accept().unwrap();
                client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut data = Vec::new();
                let mut byte = [0];
                while data.len() < 4096 && !data.ends_with(b"\r\n\r\n") {
                    client.read_exact(&mut byte).unwrap(); data.push(byte[0]);
                }
                let s = String::from_utf8(data).unwrap().to_ascii_lowercase();
                assert!(s.contains("accept: application/json, text/plain;q=0.9, */*;q=0.1"));
                assert_eq!(s.contains("x-hwid: "),send);
                assert_eq!(s.contains("x-device-os: windows"),send);
                client.write_all(format!("HTTP/1.1 302 Found\r\nLocation: http://{addr}/not-followed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            });
            let id = uuid_from_bytes([9;16]);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(2)).build().unwrap();
                let res = request(client.get(format!("http://{addr}/fixture")), send.then_some(id.as_str()))
                    .unwrap().send().await.unwrap();
                assert_eq!(res.status().as_u16(),302);
                assert!(http_error(res.status().as_u16()).starts_with("[SUB-REDIRECT]"));
                assert!(http_error(403).starts_with("[SUB-403]"));
            });
            worker.join().unwrap();
        }
    }
}

pub fn doh_query(host: &str) -> Option<Url> {
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if name.len() > 253 || !name.contains('.') || !name.split('.').all(|label|
        !label.is_empty() && label.len() <= 63 && label.bytes().all(|b|b.is_ascii_alphanumeric() || b == b'-'))
        || [".local", ".localhost", ".internal", ".lan", ".home.arpa"].iter().any(|suffix|name.ends_with(suffix))
        || name.parse::<std::net::IpAddr>().is_ok()
    { return None; }
    let mut url = Url::parse("https://dns.google/resolve").ok()?;
    url.query_pairs_mut().append_pair("name",&name).append_pair("type","A");
    Some(url)
}

pub fn doh_answers(data: &[u8], host: &str) -> Option<Vec<std::net::Ipv4Addr>> {
    let v: serde_json::Value = serde_json::from_slice(data).ok()?;
    let q = v["Question"].as_array()?;
    if v["Status"] != 0 || v["TC"] == true || q.len() != 1 || q[0]["type"] != 1
        || !q[0]["name"].as_str()?.trim_end_matches('.').eq_ignore_ascii_case(host.trim_end_matches('.'))
    { return None; }
    let mut out = Vec::new();
    for a in v["Answer"].as_array()? {
        if a["type"] == 1 {
            let ip = a["data"].as_str()?.parse().ok()?;
            if !out.contains(&ip) { out.push(ip); }
            if out.len() > 32 { return None; }
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
#[test]
fn encrypted_dns_exposes_only_public_hostname_and_matches_question() {
    assert!(doh_query("api.local").is_none());
    assert!(doh_query("PRIVATE").is_none());
    assert!(doh_query("127.0.0.1").is_none());
    assert!(doh_query("example.com/secret-token").is_none());
    assert_eq!(doh_query("ExAmple.COM.").unwrap().as_str(),"https://dns.google/resolve?name=example.com&type=A");
    let sample=br#"{"Status":0,"Question":[{"name":"example.com.","type":1}],"Answer":[{"type":1,"data":"93.184.216.34"}]}"#;
    assert_eq!(doh_answers(sample,"example.com").unwrap(),vec!["93.184.216.34".parse::<std::net::Ipv4Addr>().unwrap()]);
    assert!(doh_answers(sample,"other.com").is_none());
}
