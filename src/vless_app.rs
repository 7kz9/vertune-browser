use crate::{bundled_xray, vless_store};
use vertune::{vless_core::{self, CoreProcess, RouteMode}, vless_subscription::{parse_subscription_with_summary, Endpoint, MAX_SUBSCRIPTION_BYTES}};
use vertune::subscription_device as device;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use url::Url;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Stored {
    endpoints: Vec<Endpoint>,
    subscription: Option<String>,
    subscription_device_id: bool,
    device_ids: BTreeMap<String,String>,
    core: Option<PathBuf>,
    selected: Option<usize>,
    route: String,
    direct_domains: Vec<String>,
}
pub struct Vless {
    stored: Stored,
    pub port: Option<u16>, // Some remains selected even after sidecar failure.
    child: Option<CoreProcess>,
    connected_since: Option<Instant>,
    pending: bool,
    last_id_requested: Option<bool>,
    pub error: Option<&'static str>,
    pub storage_readable: bool,
}

impl Vless {
    pub fn new(root: &Path, enabled: bool) -> Self {
        let data = if enabled {
            vless_store::load(root).and_then(|blob| {
                blob.map(|b| serde_json::from_slice::<Stored>(&b)
                    .map_err(|_| "Не удалось прочитать сохранённую подписку."))
                    .transpose()
            })
        } else { Ok(None) };
        let readable = data.is_ok();
        Self {
            stored: data.unwrap_or_default().unwrap_or_default(),
            port: None,
            child: None,
            connected_since: None,
            pending: false,
            last_id_requested: None,
            error: (!readable).then_some("Не удалось открыть хранилище VLESS. Можно удалить сохранённые данные."),
            storage_readable: readable,
        }
    }
    fn persist(&mut self, root: &Path) {
        if !self.storage_readable {
            self.error = Some("Хранилище недоступно. Изменения действуют до закрытия браузера.");
            return;
        }
        let result = serde_json::to_vec(&self.stored).map_err(|_| "Сохранение недоступно")
            .and_then(|data| vless_store::save(root, &data));
        if result.is_err() {
            self.error = Some("Не удалось сохранить данные VLESS. Изменения действуют до закрытия браузера.");
        }
    }
    pub fn status(&self) -> Value {
        let route = match self.stored.route.as_str() {
            "domesticTunnel" | "allTunnel" => self.stored.route.as_str(),
            _ => "domesticDirect",
        };
        let phase = if self.port.is_some() {
            if self.child.is_some() { "active" } else { "blocked" }
        } else if self.pending { "loading" }
        else if self.stored.endpoints.is_empty() { "off" }
        else { "ready" };
        let bundled = bundled_xray::candidate().is_some();
        json!(["vpnStatus", 0, {
            "locations": self.stored.endpoints.iter().enumerate().map(|(i,p)|json!({"label":display_label(i,p)})).collect::<Vec<_>>(),
            "selected": self.stored.selected.filter(|i|*i < self.stored.endpoints.len()),
            "route": route,
            "directDomains": self.stored.direct_domains.iter().take(64).collect::<Vec<_>>(),
            "coreReady": bundled || self.stored.core.is_some(),
            "bundledCore": if bundled { Some(bundled_xray::version()) } else { None },
            "phase":phase, "error":self.error,
            "connectedSeconds": if phase == "active" { self.connected_since.map(|t|t.elapsed().as_secs()) } else { None },
            "hasSubscription":self.stored.subscription.is_some(),
            "sendDeviceId":self.stored.subscription_device_id,
            "lastIdRequested":self.last_id_requested
        }])
    }
    pub fn begin_import(&mut self, root: &Path, new: Option<&str>, send: bool) -> Option<(String,Option<String>)> {
        if self.pending || self.port.is_some() { return None; }
        self.error = None;
        let input = match new {
            Some(value) => value.trim().to_owned(),
            None => self.stored.subscription.clone()?,
        };
        let local = is_local_json(&input) || input.starts_with("vless://");
        self.last_id_requested = (!local).then_some(send);
        let limit = if is_local_json(&input) { MAX_SUBSCRIPTION_BYTES } else { 8192 };
        if input.is_empty() || input.len() > limit {
            self.error = Some(if local && is_local_json(&input) {
                "Файл конфигурации слишком большой."
            } else { "Ссылка отсутствует или слишком длинная." });
            return None;
        }
        let identity = if send && !local {
            match self.device_for(root,&input) {
                Ok(id) => Some(id),
                Err(message) => { self.error = Some(message); return None; }
            }
        } else { None };
        self.pending = true;
        Some((input,identity))
    }
    fn device_for(&mut self, root: &Path, input: &str) -> Result<String, &'static str> {
        let origin = device::https_origin(input).ok_or("ID можно отправить только серверу подписки по HTTPS.")?;
        if !self.storage_readable {
            return Err("Не удалось сохранить ID Vertune. Запрос не отправлен.");
        }
        if let Some(id) = self.stored.device_ids.get(&origin) { return Ok(id.clone()); }
        if self.stored.device_ids.len() >= 16 { return Err("Достигнут предел сохранённых ID Vertune."); }
        let id = device::new_id()?;
        self.stored.device_ids.insert(origin.clone(), id.clone());
        // Persist before registering: retrying a failed request reuses the same ID.
        if serde_json::to_vec(&self.stored).map_err(|_| "ID")
            .and_then(|b| vless_store::save(root,&b)).is_err()
        {
            self.stored.device_ids.remove(&origin);
            return Err("Не удалось сохранить ID Vertune. Запрос не отправлен.");
        }
        Ok(id)
    }
    pub fn finish_import(&mut self, root: &Path, result: Result<Import, &'static str>) {
        self.pending = false;
        match result {
            Ok((new, endpoints, skipped, sent_id)) => {
                let previous = self.stored.selected.and_then(|i| self.stored.endpoints.get(i));
                self.stored.selected = previous.and_then(|old| endpoints.iter().position(|p|
                    old.id == p.id && old.host == p.host && old.port == p.port
                    && old.transport == p.transport)).or(Some(0));
                self.stored.endpoints = endpoints;
                self.stored.subscription = new;
                self.stored.subscription_device_id = sent_id;
                self.error = (skipped > 0).then_some("Неподдерживаемые локации пропущены.");
                self.persist(root);
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub fn core(&mut self, root: &Path, path: PathBuf) {
        if self.port.is_some() { return; }
        if !path.is_absolute() || !path.file_name().and_then(|s|s.to_str())
            .is_some_and(|s|s.eq_ignore_ascii_case("xray.exe")) || !path.is_file()
        {
            self.error = Some("Выберите xray.exe из официальной сборки Xray.");
            return;
        }
        self.stored.core = Some(path);
        self.error = None;
        self.persist(root);
    }
    pub fn forget(&mut self, root: &Path) {
        if self.port.is_some() || self.pending { return; }
        match vless_store::forget(root) {
            Ok(()) => *self = Self::new(root, true),
            Err(_) => self.error = Some("Не удалось удалить сохранённые данные VLESS."),
        }
    }
    pub fn connect(&mut self, root: &Path, args: &Value) -> Result<(), &'static str> {
        if self.pending { return Err("Дождитесь загрузки подписки."); }
        if std::env::vars_os().any(|(k,_)| k.to_string_lossy().to_ascii_uppercase().starts_with("WEBVIEW2_")) {
            return Err("Подключение отключено: обнаружено переопределение настроек WebView2.");
        }
        let index = args["index"].as_u64().and_then(|i|usize::try_from(i).ok())
            .ok_or("Сначала выберите локацию.")?;
        let endpoint = self.stored.endpoints.get(index).ok_or("Локация больше недоступна.")?;
        let bundle = bundled_xray::candidate();
        let path = bundle.as_ref().or(self.stored.core.as_ref())
            .ok_or("Сначала выберите официальный xray.exe.")?;
        let _hold_bundle = bundle.as_ref().map(|p| bundled_xray::verify(p)).transpose()?;
        let name = args["route"].as_str().ok_or("Выберите правило маршрутизации.")?;
        let route = match name {
            "domesticDirect" => RouteMode::DomesticDirect,
            "domesticTunnel" => RouteMode::DomesticTunnel,
            "allTunnel" => RouteMode::AllTunnel,
            _ => return Err("Неизвестное правило маршрутизации."),
        };
        let direct = args["directDomains"].as_array().ok_or("Список исключений некорректен.")?;
        if direct.len() > 40 { return Err("Допускается не больше 40 исключений."); }
        let direct = direct.iter().map(|s|s.as_str().map(str::to_owned)
            .ok_or("Укажите в исключениях только домены.")).collect::<Result<Vec<_>,_>>()?;
        let reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_|"Не удалось выделить локальный порт.")?;
        let port = reservation.local_addr().map_err(|_|"Не удалось выделить локальный порт.")?.port();
        let config = vless_core::make_config(endpoint, port, route, &direct)?;
        drop(reservation);
        let child = CoreProcess::start(path, config, port)?;
        self.port = Some(port);
        self.child = Some(child);
        self.connected_since = Some(Instant::now());
        self.error = None;
        self.stored.route = name.into();
        self.stored.direct_domains = direct;
        self.stored.selected = Some(index);
        self.persist(root);
        Ok(())
    }
    pub fn check(&mut self) -> bool {
        if self.child.as_mut().is_some_and(|p|!p.is_running()) {
            self.child = None;
            self.connected_since = None;
            self.error = Some("Xray остановился. Сайты не переключены на прямое соединение.");
            true
        } else { false }
    }
    pub fn blocked(&self) -> bool { self.port.is_some() && self.child.is_none() }
    pub fn disconnect(&mut self) {
        self.child = None;
        self.connected_since = None;
        self.port = None;
        self.error = None;
    }
}

fn is_local_json(input: &str) -> bool {
    input.trim_start().trim_start_matches('\u{feff}').trim_start().starts_with(['{', '['])
}

pub type Import = (Option<String>, Vec<Endpoint>, usize, bool);
pub async fn import(input: String, identity: Option<String>, fallback_dns: bool) -> Result<Import, &'static str> {
    if is_local_json(&input) || input.starts_with("vless://") {
        return parse_subscription_with_summary(input.as_bytes()).map(|v|(None,v.endpoints,v.unsupported_count,false));
    }
    let url = Url::parse(&input).map_err(|_|"Вставьте VLESS-ключ или HTTPS-ссылку на подписку.")?;
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty()
        || url.password().is_some() || url.fragment().is_some()
    {
        return Err("Нужна обычная HTTPS-ссылка на подписку.");
    }
    let host = url.host_str().unwrap();
    let port = url.port_or_known_default().unwrap_or(443);
    let wait = if fallback_dns { 5 } else { 12 };
    let addrs: Vec<SocketAddr> = match tokio::time::timeout(Duration::from_secs(wait),
        tokio::net::lookup_host((host,port))).await {
        Ok(Ok(addrs)) => addrs.take(33).collect(),
        Ok(Err(_)) => return Err("[SUB-DNS] Windows не смогла определить адрес сервера подписки. Запрос не отправлен."),
        Err(_) if fallback_dns => resolve_google(host,port).await?,
        Err(_) => return Err("[SUB-DNS-TIMEOUT] DNS не ответил вовремя. Запрос не отправлен."),
    };
    if addrs.is_empty() || addrs.len() > 32 || addrs.iter().any(|s|!public_ip(s.ip())) {
        return Err("[SUB-ADDRESS] DNS не вернул подходящий публичный адрес. Запрос не отправлен.");
    }
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host,&addrs).timeout(Duration::from_secs(12))
        .user_agent(concat!("Vertune/", env!("CARGO_PKG_VERSION"), " VLESS subscription")).build().map_err(|_|"[SUB-CLIENT] Не удалось запустить HTTPS-клиент. Запрос не отправлен.")?;
    let mut res = device::request(client.get(url), identity.as_deref())?.send()
        .await.map_err(|e| if e.is_timeout() {
            "[SUB-TIMEOUT] Сервер не ответил по HTTPS вовремя."
        } else if e.is_connect() {
            "[SUB-CONNECT] Не удалось установить HTTPS-соединение с сервером подписки."
        } else {
            "[SUB-HTTPS] Запрос HTTPS завершился без ответа сервера."
        })?;
    if !res.status().is_success() {
        return Err(device::http_error(res.status().as_u16()));
    }
    let announce = res.headers().get("announce").and_then(|v|v.to_str().ok()).map(str::to_owned);
    let mut data = Vec::new();
    while let Some(part) = res.chunk().await.map_err(|_|"[SUB-BODY] Сервер прервал передачу списка локаций.")? {
        if data.len().saturating_add(part.len()) > MAX_SUBSCRIPTION_BYTES {
            return Err("Ответ подписки слишком большой.");
        }
        data.extend_from_slice(&part);
    }
    if device::is_device_placeholder(&data, announce.as_deref()) {
        return Err(if identity.is_some() { device::ID_REJECTED } else { device::NEED_ID });
    }
    parse_subscription_with_summary(&data).map(|v|(Some(input),v.endpoints,v.unsupported_count,identity.is_some()))
}

async fn resolve_google(host: &str, port: u16) -> Result<Vec<SocketAddr>, &'static str> {
    const ERR: &str = "[SUB-DOH] Резервный DNS Google не дал адрес. Запрос подписки не отправлен.";
    let query = device::doh_query(host).ok_or(ERR)?;
    let bootstrap = [SocketAddr::from(([8,8,8,8],443)),SocketAddr::from(([8,8,4,4],443))];
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs("dns.google",&bootstrap).timeout(Duration::from_secs(8))
        .build().map_err(|_|ERR)?;
    let mut response = client.get(query).header("Accept","application/dns-json")
        .send().await.map_err(|_|ERR)?;
    if !response.status().is_success() { return Err(ERR); }
    let mut bytes=Vec::new();
    while let Some(part)=response.chunk().await.map_err(|_|ERR)? {
        if bytes.len().saturating_add(part.len()) > 32768 { return Err(ERR); }
        bytes.extend_from_slice(&part);
    }
    Ok(device::doh_answers(&bytes,host).ok_or(ERR)?.into_iter()
        .map(|ip|SocketAddr::new(IpAddr::V4(ip),port)).collect())
}

fn display_label(index: usize, profile: &Endpoint) -> String {
    let l = profile.label.trim();
    if l.is_empty() || l.contains(&profile.id) || l.contains(&profile.host)
        || l.contains("://") || l.contains('@') || l.chars().any(|c|c.is_control())
    {
        format!("Локация {}", index + 1)
    } else { l.chars().take(80).collect() }
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [x,y,z,_] = a.octets();
            !matches!(x,0|10|127|224..=255)
                && !(x==169 && y==254) && !(x==172 && (16..=31).contains(&y))
                && !(x==192 && (y==168 || y==0 || (y==88 && z==99)))
                && !(x==100 && (64..=127).contains(&y))
                && !(x==198 && ((18..=19).contains(&y) || (y==51 && z==100)))
                && !(x==203 && y==0 && z==113)
        }
        IpAddr::V6(a) => {
            let [a,b,..] = a.segments();
            (0x2000..=0x3fff).contains(&a)
                && !(a==0x2001 && (b<=0x01ff || b==0x0db8))
                && a!=0x2002 && a!=0x3fff
        }
    }
}

pub fn choose_core() -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::{
        Foundation::HWND,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST,
            FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH},
    };
    unsafe {
        // The WebView2 UI thread is already initialized for COM.
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog,None,CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST).ok()?;
        dialog.SetTitle(windows::core::w!("Выберите официальный xray.exe")).ok()?;
        dialog.Show(HWND::default()).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Some(path)
    }
}
