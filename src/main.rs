#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod engine;
mod native;
use vertune::network;
mod jobs;
mod startup;
mod vless_app;
mod bundled_xray;
mod vless_store;
use vertune::profile;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::Icon,
    window::{ResizeDirection, Window, WindowBuilder},
};
use wry::{
    MemoryUsageLevel, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};
#[derive(serde::Deserialize)]
struct Command(String, u64, Value, #[serde(default)] Option<u64>);
type Proxy = EventLoopProxy<Value>;

#[derive(Default)]
struct DrawerWatch {
    generation: u64,
    shell_generation: Option<u64>,
    watched: HashMap<u64, u64>,
}
impl DrawerWatch {
    fn stop(&mut self, tab: u64, pages: &HashMap<u64, WebView>) {
        if self.watched.remove(&tab).is_some() {
            if let Some(page) = pages.get(&tab) {
                self.generation += 1;
                engine::cancel_drawer_outside(page, self.generation);
            }
        }
    }
    fn reset(&mut self, pages: &HashMap<u64, WebView>) {
        for tab in self.watched.keys().copied().collect::<Vec<_>>() {
            self.stop(tab, pages);
        }
    }
    fn arm(&mut self, tab: u64, pages: &HashMap<u64, WebView>, proxy: &Proxy) {
        if self.shell_generation.is_none() || self.watched.contains_key(&tab) {
            return;
        }
        if let Some(page) = pages.get(&tab) {
            self.generation += 1;
            self.watched.insert(tab, self.generation);
            engine::watch_drawer_outside(page, tab, self.generation, proxy.clone());
        }
    }
    fn rearm(&mut self, tab: u64, pages: &HashMap<u64, WebView>, proxy: &Proxy) {
        self.stop(tab, pages);
        self.arm(tab, pages, proxy);
    }
}


fn page(
    window: &Window,
    ctx: &mut WebContext,
    id: u64,
    url: &str,
    proxy: &Proxy,
    safe: bool,
    private: bool,
    engine: &engine::Engine,
    vpn_port: Option<u16>,
) -> Result<WebView, String> {
    let (title, load, popup, download, source) = (
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
    );
    let args = if let Some(port) = vpn_port {
        // No DIRECT fallback. Runtime-dependent UDP mitigations do not make
        // this an OS VPN; WebView2's built-in local loopback exemptions remain.
        format!("--proxy-server=http://127.0.0.1:{port} --disable-quic --force-webrtc-ip-handling-policy=disable_non_proxied_udp")
    } else if safe { "--disable-gpu".to_owned() } else { String::new() };
    let view = WebViewBuilder::with_web_context(ctx)
        .with_additional_browser_args(args)
        .with_incognito(private)
        .with_browser_extensions_enabled(!private && !safe && vpn_port.is_none())
        .with_visible(false)
        .with_focused(false)
        // Enable the engine’s Ctrl+wheel page zoom, not zoom of the shell.
        .with_hotkeys_zoom(true)
        .with_navigation_handler(|s| network::web(&s) || s == "about:blank")
        .with_new_window_req_handler(move |s| {
            if network::web(&s) {
                let _ = popup.send_event(json!(["popup", id, s]));
            }
            false
        })
        .with_document_title_changed_handler(move |s| {
            let _ = title.send_event(json!(["title", id, s]));
        })
        .with_download_completed_handler(move |_, path, ok| {
            let _ = download.send_event(json!(["download",id,{"path":path,"ok":ok}]));
        })
        .with_on_page_load_handler(move |event, s| {
            let _ = load.send_event(json!([
                if matches!(event, wry::PageLoadEvent::Started) {
                    "start"
                } else {
                    "done"
                },
                id,
                s
            ]));
        })
        .build_as_child(window)
        .map_err(|e| e.to_string())?;
    engine.attach(&view, private, id, proxy.clone()).map_err(|e| e.to_string())?;
    // Also report pushState and fragment changes on single-page sites.
    unsafe {
        if let Ok(core) = view.controller().CoreWebView2() {
            let mut token = Default::default();
            let _ = core.add_SourceChanged(
                &webview2_com::SourceChangedEventHandler::create(Box::new(move |sender, args| {
                    let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                    let mut new_document = windows::Win32::Foundation::BOOL::default();
                    args.IsNewDocument(&mut new_document)?;
                    // Capture the URL with its event; another source change may already
                    // have happened when the application handles the queued message.
                    let mut uri = windows::core::PWSTR::null();
                    sender.Source(&mut uri)?;
                    let uri = webview2_com::take_pwstr(uri);
                    let _ = source.send_event(json!(["source", id, uri, !new_document.as_bool()]));
                    Ok(())
                })),
                &mut token,
            );
        }
    }
    if native::shortcuts(&view, id, proxy.clone()).is_err() {
        startup::log("content shortcut registration failed");
    }
    view.load_url(url).map_err(|e| e.to_string())?;
    engine::watch_audio(&view, id, proxy.clone());
    Ok(view)
}

type Preview = (u64, u64, u64, String, String, String); // tab, request, generation, URL, host, selector
fn clear_cosmetic_preview(
    preview: &mut Option<Preview>,
    generation: &mut u64,
    pages: &HashMap<u64, WebView>,
    tab: Option<u64>,
) {
    if preview.as_ref().is_some_and(|p| tab.is_none_or(|id| p.0 == id)) {
        let old = preview.take().unwrap();
        *generation += 1;
        if let Some(view) = pages.get(&old.0) {
            engine::clear_cosmetic_preview(view, *generation);
        }
    }
}

fn cosmetic_for(
    page: &WebView,
    settings: &Value,
    rules: Option<&vertune::cosmetic::Rules>,
    generation: u64,
) {
    let Some(url) = page.url().ok().and_then(|u| url::Url::parse(&u).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https")) else { return };
    let Some(host) = url.host_str().and_then(vertune::cosmetic::normalize_host) else { return };
    let origin = url.origin().ascii_serialization();
    let allowed = settings["block"] != false
        && !settings["exceptions"].as_array().is_some_and(|items|
            items.iter().any(|e| e.as_str() == Some(origin.as_str())));
    let selectors = if allowed {
        rules.map_or_else(Vec::new, |rules| rules.selectors(&host))
    } else {
        Vec::new()
    };
    engine::apply_cosmetic(page, &host, &origin, &selectors, allowed, generation);
}

fn emit(ui: &WebView, v: &Value) {
    let _ = ui.evaluate_script(&format!("receive({v})"));
}
fn main() {
    if let Err(e) = run() {
        startup::log(&format!("WebView2 init error: {e}"));
        startup::alert();
    }
}
fn run() -> wry::Result<()> {
    let root = profile::directory();
    let safe = std::env::args_os().any(|a| a == "--safe-mode");
    let private = std::env::args_os().any(|a| a == "--private");
    // Reserve the regular profile before starting WebView2 or touching its logs
    // and saved session. Private and safe launches do not write regular state.
    let profile_lease = if private || safe {
        None
    } else {
        match profile::lock_normal(&root) {
            Ok(lease) => Some(lease),
            Err(error) => {
                startup::profile_unavailable(error.kind() == std::io::ErrorKind::WouldBlock);
                return Ok(());
            }
        }
    };
    let engine = engine::Engine::default();
    let mut manager: Option<WebView> = None;
    let mut direct = Vec::<jobs::Direct>::new();
    let mut syncing = false;
    let web_root = profile::runtime_directory(&root, private, safe);
    let _ = std::fs::create_dir_all(&web_root);
    startup::begin(&web_root, safe);
    let mut ctx = WebContext::new(Some(web_root.join("Web")));
    let mut shell = WebContext::new(Some(web_root.join("Shell")));
    let events = EventLoopBuilder::<Value>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(if safe { "Vertune (Safe mode)" } else { "Vertune" })
        .with_window_icon(Icon::from_resource(1, Some(tao::dpi::PhysicalSize::new(32, 32))).ok())
        .with_taskbar_icon(Icon::from_resource(1, Some(tao::dpi::PhysicalSize::new(64, 64))).ok())
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1280., 820.))
        .with_min_inner_size(LogicalSize::new(820., 560.))
        .build(&events)
        .unwrap();
    let proxy = events.create_proxy();
    let ipc = proxy.clone();
    let html = include_str!("../ui/index.html")
        .replace("/*CSS*/", include_str!("../ui/style.css"))
        .replace("/*ICONS*/", include_str!("../ui/icons.js"))
        .replace("/*APP*/", include_str!("../ui/app.js"))
        .replace("/*FEATURES*/", include_str!("../ui/features.js"))
        .replace("/*DESIGN*/", include_str!("../ui/design.js"));
    startup::log("window ready");
    let ui = WebViewBuilder::with_web_context(&mut shell)
        .with_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: window.inner_size().into(),
        })
        .with_additional_browser_args(if safe { "--disable-gpu" } else { "" })
        .with_browser_accelerator_keys(false)
        .with_hotkeys_zoom(false)
        .with_background_color((33, 33, 33, 255))
        // Wry maps the luma handler to https://luma.* on WebView2.
        // No local server, file access or internet connection is needed.
        .with_https_scheme(true)
        .with_custom_protocol("luma".into(), move |_, req| {
            use std::borrow::Cow;
            let (status, mime, bytes): (u16, &str, Cow<'static, [u8]>) =
                match (req.uri().host(), req.uri().path()) {
                    (Some("invalid"), "/") => {
                        startup::log("served embedded HTML");
                        (
                            200,
                            "text/html; charset=utf-8",
                            Cow::Owned(html.as_bytes().to_vec()),
                        )
                    }
                    (Some("invalid"), path) => match vertune::art::get(path) {
                        Some((mime, data)) => (200, mime, Cow::Borrowed(data)),
                        None => (404, "text/plain", Cow::Borrowed(&[])),
                    },
                    _ => (404, "text/plain", Cow::Borrowed(&[])),
                };
            wry::http::Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .header("Cache-Control", "no-store")
                .body(bytes)
                .unwrap()
        })
        .with_url(startup::ORIGIN)
        .with_navigation_handler(|s| s == startup::ORIGIN)
        .with_on_page_load_handler(|event, _| {
            startup::log(if matches!(event, wry::PageLoadEvent::Started) {
                "navigation started"
            } else {
                "navigation ended"
            })
        })
        .with_new_window_req_handler(|_| false)
        .with_ipc_handler(move |req| {
            if req.uri().to_string() != startup::ORIGIN {
                return;
            }
            if let Ok(Command(cmd, id, data, key)) = serde_json::from_str(req.body()) {
                let _ = ipc.send_event(json!([cmd, id, data, key]));
            }
        })
        .build_as_child(&window)?;
    startup::log("shell controller created");
    if native::shortcuts(&ui, 0, proxy.clone()).is_err() {
        startup::log("shell shortcut registration failed");
    }
    ui.set_visible(true)?;
    let error = proxy.clone();
    let mut writer = profile::Writer::start(root.clone(), move || {
        let _ = error.send_event(json!(["failure", 0, "Не удалось записать профиль."]));
    });
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut client = network::client();
    let mut vpn = vless_app::Vless::new(&root, !private && !safe);
    let mut vpn_context: Option<WebContext> = None;
    let vpn_import_result = std::sync::Arc::new(std::sync::Mutex::new(None));
    let mut favicon_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    if !private && !safe {
        let tick = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            if tick.send_event(json!(["vpnWatch",0,null])).is_err() { break; }
        });
    }
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
    let mut pages: HashMap<u64, WebView> = HashMap::new();
    let mut sleep_exceptions = HashSet::<String>::new();
    let mut sleep_loading = HashSet::<u64>::new();
    // Pending requests remain tracked (marked canceled) until their callback
    // returns. Never overlap two suspend operations on the same controller.
    let mut sleep_pending = HashMap::<u64, (u64, bool)>::new();
    let mut audio_known = HashSet::<u64>::new();
    let mut suspended = HashSet::<u64>::new();
    let mut cosmetic = if safe || private { None } else {
        match vertune::cosmetic::Rules::open(root.join("cosmetic.json")) {
            Ok(rules) => Some(rules),
            Err(_) => {
                startup::log("cosmetic rules could not be opened");
                None
            }
        }
    };
    let mut selector_update = 0u64;
    let mut preview: Option<Preview> = None;
    let mut preview_generation = 0u64;
    let mut picking: Option<(u64, u64, String)> = None;
    let mut active = 0;
    let mut drawer = None;
    let mut drawer_watch = DrawerWatch::default();
    let mut left = 0u64;
    let mut vertical = false;
    let mut left_sidebar = true;
    let mut mounted = false;
    let timer = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(12));
        let _ = timer.send_event(json!(["startup_timeout", 0, null]));
    });
    native::layout(&window, &ui, None, None, None, false, left_sidebar);
    let handler = move |event: Event<Value>,
                        _: &tao::event_loop::EventLoopWindowTarget<Value>,
                        flow: &mut ControlFlow| {
        // The event loop owns the lease until this application instance ends.
        let _lease = &profile_lease;
        *flow = ControlFlow::Wait;
        let old = active;
        let old_left = left;
        let mut vpn_reset = None;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                vpn.disconnect();
                if !mounted {
                    writer.finish();
                    *flow = ControlFlow::Exit;
                    return;
                }
                let _ = ui.evaluate_script("shutdown()");
                return;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {}
            Event::UserEvent(v) => {
                let id = v[1].as_u64().unwrap_or_default();
                let arg = v[2].as_str().unwrap_or("");
                let cmd = v[0].as_str().unwrap_or("");
                match cmd {
                    "mounted" => {
                        mounted = true;
                        startup::log("UI initialized");
                        return;
                    }
                    "startup_timeout" => {
                        if !mounted {
                            startup::log("no UI acknowledgement after 12 s");
                            startup::alert();
                        }
                        return;
                    }
                    "ui_error" => {
                        startup::log(&format!(
                            "script error at line {}",
                            v[2].as_u64().unwrap_or(0)
                        ));
                        return;
                    }
                    "ready" => {
                        startup::log("IPC ready");
                        emit(
                            &ui,
                            &json!([
                                                            "boot",
                                                            0,
                                                            if safe||private {
                                                                Value::Null
                                                            } else {
                                                                profile::read(&root)
                                                            },
                                                            {"private":private,"safe":safe}
                            ]),
                        );
                    }
                    "save" => {
                        if !safe && !private {
                            writer.save(&v[2]);
                        }
                        return;
                    }
                    "quit" => {
                        vpn.disconnect();
                        if !safe && !private {
                            writer.save(&v[2]);
                        }
                        writer.finish();
                        *flow = ControlFlow::Exit;
                        return;
                    }
                    "min" => {
                        window.set_minimized(true);
                        return;
                    }
                    "max" => {
                        window.set_maximized(!window.is_maximized());
                        return;
                    }
                    "drag" => {
                        let _ = window.drag_window();
                        return;
                    }
                    "resize" => {
                        use ResizeDirection::*;
                        let _ = window.drag_resize_window(match arg {
                            "e" => East,
                            "n" => North,
                            "s" => South,
                            "w" => West,
                            "ne" => NorthEast,
                            "nw" => NorthWest,
                            "sw" => SouthWest,
                            _ => SouthEast,
                        });
                        return;
                    }
                    "vertical" => vertical = v[2] == true,
                    "leftSidebar" => {
                        if let Some(visible) = v[2].as_bool() {
                            left_sidebar = visible;
                        }
                    }
                    "split" => {
                        left = if id != active
                            && pages.contains_key(&id)
                            && pages.contains_key(&active)
                        {
                            id
                        } else {
                            0
                        };
                    }
                    "drawer" => {
                        drawer = native::DrawerSide::from_ipc(v[2].as_str());
                        drawer_watch.reset(&pages);
                        drawer_watch.shell_generation = drawer.and_then(|_| v[3].as_u64());
                        drawer_watch.arm(active, &pages, &proxy);
                        drawer_watch.arm(left, &pages, &proxy);
                        if drawer.is_none() {
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, None);
                        }
                    }
                    "drawerOutsideNative" => {
                        if drawer.is_some() && (id == active || id == left)
                            && v[3].as_u64().is_some_and(|generation| drawer_watch.watched.get(&id) == Some(&generation))
                        {
                            if let Some(shell_generation) = drawer_watch.shell_generation.take() {
                                drawer_watch.reset(&pages);
                                emit(&ui, &json!(["drawerOutside",id,null,shell_generation]));
                            }
                        }
                        return;
                    }
                    "vpnStatus" if !safe && !private => {
                        emit(&ui, &vpn.status());
                        return;
                    }
                    "vpnImport" | "vpnRefresh" if !safe && !private => {
                        let input = if cmd == "vpnImport" { v[2]["input"].as_str() } else { None };
                        if cmd == "vpnImport" && input.is_none() { return; }
                        if let Some((input, identity)) = vpn.begin_import(&root, input, v[2]["sendDeviceId"] == true) {
                            let fallback_dns = v[2]["fallbackDns"] == true;
                            let tx = proxy.clone();
                            let output = vpn_import_result.clone();
                            rt.spawn(async move {
                                let result = vless_app::import(input, identity, fallback_dns).await;
                                if let Ok(mut slot) = output.lock() { *slot = Some(result); }
                                let _ = tx.send_event(json!(["vpnImportDone",0,null]));
                            });
                        }
                        emit(&ui, &vpn.status());
                        return;
                    }
                    "vpnImportDone" if !safe && !private => {
                        if let Some(result) = vpn_import_result.lock().ok().and_then(|mut slot|slot.take()) {
                            vpn.finish_import(&root, result);
                        }
                        emit(&ui, &vpn.status());
                        return;
                    }
                    "vpnChooseCore" if !safe && !private && vpn.port.is_none() => {
                        if let Some(path) = vless_app::choose_core() { vpn.core(&root, path); }
                        emit(&ui, &vpn.status());
                        return;
                    }
                    "vpnForget" if !safe && !private => {
                        vpn.forget(&root);
                        emit(&ui, &vpn.status());
                        return;
                    }
                    "vpnConnect" if !safe && !private => {
                        let has_download = direct.iter().map(jobs::Direct::info)
                            .chain(engine.list_downloads()).any(|j|matches!(j["status"].as_str(),Some("active"|"paused")));
                        if has_download {
                            vpn.error = Some("Завершите или отмените загрузки перед сменой маршрута.");
                        } else {
                            match vpn.connect(&root, &v[2]) {
                                Ok(()) => {
                                    let port = vpn.port.expect("proxy port after connect");
                                    let instance = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
                                    vpn_context = Some(WebContext::new(Some(web_root.join("VlessWeb").join(format!("{instance}-{port}")))));
                                    vpn_reset = Some(true);
                                }
                                Err(error) => vpn.error = Some(error),
                            }
                        }
                        emit(&ui, &vpn.status());
                    }
                    "vpnDisconnect" if !safe && !private => {
                        if vpn.port.is_some() {
                            vpn.disconnect();
                            vpn_reset = Some(false);
                        }
                        emit(&ui, &vpn.status());
                    }
                    "vpnWatch" if !safe && !private => {
                        if vpn.check() {
                            vpn_reset = Some(false);
                            emit(&ui, &vpn.status());
                        } else { return; }
                    }
                    "go" | "show" => {
                        if vpn.blocked() && network::web(arg) {
                            emit(&ui,&json!(["pageError",id,"VLESS недоступен. Прямое соединение выключено."]));
                            return;
                        }
                        if cmd == "go" {
                            drawer_watch.stop(id, &pages);
                        }
                        if id != active || cmd == "go" {
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, None);
                            if let Some((tab, generation, _)) = picking.take() {
                                if let Some(view) = pages.get(&tab) {
                                    engine::cancel_picker(view, generation);
                                }
                                emit(&ui, &json!(["cosmeticCancelled",tab,null,generation]));
                            }
                        }
                        left = 0;
                        active = id;
                        if network::web(arg) {
                            if let Some(view) = pages.get(&id) {
                                engine::resume(view);
                                if cmd == "go" {
                                    if view.load_url(arg).is_ok() {
                                        sleep_loading.insert(id);
                                    } else {
                                        emit(&ui, &json!(["failure", id, "Не удалось открыть адрес."]));
                                    }
                                }
                            } else {
                                let page_ctx = if vpn.port.is_some() {
                                    let Some(context) = vpn_context.as_mut() else { return };
                                    context
                                } else { &mut ctx };
                                match page(
                                    &window, page_ctx, id, arg, &proxy, safe, private, &engine, vpn.port,
                                ) {
                                    Ok(p) => {
                                        pages.insert(id, p);
                                        sleep_loading.insert(id);
                                    }
                                    Err(e) => {
                                        startup::log(&format!("page init error: {e}"));
                                        emit(&ui,&json!(["pageError",id,"Не удалось открыть WebView2. Адрес оставлен в строке."]));
                                    }
                                }
                            }
                        }
                    }
                    "close" => {
                        drawer_watch.stop(id, &pages);
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        if picking.as_ref().is_some_and(|(tab,_,_)| *tab == id) {
                            if let Some((tab,generation,_)) = picking.take() {
                                emit(&ui,&json!(["cosmeticCancelled",tab,null,generation]));
                            }
                        }
                        if left == id || active == id {
                            left = 0;
                        }
                        pages.remove(&id);
                        engine.forget_view(id);
                        sleep_loading.remove(&id);
                        sleep_pending.remove(&id);
                        audio_known.remove(&id);
                        suspended.remove(&id);
                        if active == id {
                            active = 0;
                        }
                    }
                    "back" | "forward" | "reload" => {
                        drawer_watch.stop(id, &pages);
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        if let Some(view) = pages.get(&id) {
                            native::navigate(view, cmd)
                        }
                        return;
                    }
                    "closeActiveTab" => {
                        // Defers shell IPC until the accelerator callback returns.
                        // Ignore a queued event from a tab that is no longer visible.
                        if id == 0 || id == active || id == left {
                            emit(&ui, &json!(["closeActiveTab", id, active]));
                        }
                        return;
                    }
                    "shortcut" => {
                        let _ = ui.focus();
                        emit(&ui, &v);
                        return;
                    }
                    "source" => {
                        if id == active || id == left {
                            drawer_watch.rearm(id, &pages, &proxy);
                        }
                        if preview.as_ref().is_some_and(|p| p.0 == id &&
                            pages.get(&id).and_then(|view| view.url().ok()).as_ref() != Some(&p.3)) {
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        }

                        if pages.contains_key(&id) {
                            emit(&ui, &json!(["url", id, arg, v[3]]));
                        }
                        return;
                    }
                    "favicon" => {
                        if vpn.blocked() { return; }
                        favicon_tasks.retain(|task| !task.is_finished());
                        let (tx, c, site, limit) = (
                            proxy.clone(),
                            client.clone(),
                            arg.to_string(),
                            permits.clone(),
                        );
                        favicon_tasks.push(rt.spawn(async move {
                            let _permit = limit.acquire_owned().await;
                            if let Some(data) = network::favicon(c, site.clone()).await {
                                let _ = tx.send_event(json!(["icon", 0, site, data]));
                            }
                        }));
                        return;
                    }
                    "policy" => {
                        let old = engine.policy.replace(v[2].clone());
                        if !safe && (old["block"] != v[2]["block"] || old["exceptions"] != v[2]["exceptions"]) {
                            selector_update += 1;
                            for page in pages.values() {
                                cosmetic_for(page, &v[2], cosmetic.as_ref(), selector_update);
                            }
                        }
                        return;
                    }

                    "cosmeticPreview" => {
                        let Some(request) = v[3].as_u64() else { return };
                        let problem = |s: &str| emit(&ui, &json!(["cosmeticError",id,s,request]));
                        if cosmetic.is_none() || drawer.is_none() || active != id {
                            problem("Откройте настройки сайта в активной вкладке.");
                            return;
                        }
                        let Some(view) = pages.get(&id) else { return };
                        let (Some(host), Ok(address)) = (engine::cosmetic_host(view), view.url()) else {
                            problem("Предпросмотр доступен только на веб-страницах.");
                            return;
                        };
                        if v[2]["host"].as_str() != Some(&host) {
                            problem("Активный сайт изменился.");
                            return;
                        }
                        let Some(selector) = v[2]["selector"].as_str()
                            .filter(|s| vertune::cosmetic::validate_selector(s)) else {
                            problem("Этот селектор не поддерживается.");
                            return;
                        };
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, None);
                        preview_generation += 1;
                        preview = Some((id, request, preview_generation, address.clone(), host.clone(), selector.to_owned()));
                        engine::preview_cosmetic(view, &host, &address, selector, preview_generation, request, id, proxy.clone());
                        return;
                    }
                    "cosmeticPreviewClear" => {
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        return;
                    }
                    "cosmeticPreviewNative" => {
                        let Some((tab,request,generation,address,host,selector)) = &preview else { return };
                        if id != *tab || active != *tab || drawer.is_none() || v[3].as_u64() != Some(*request)
                            || v[4].as_u64() != Some(*generation)
                        {
                            return;
                        }
                        if pages.get(tab).and_then(|view| view.url().ok()).as_ref() != Some(address) {
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                            return;
                        }
                        if v[2] == true {
                            emit(&ui, &json!(["cosmeticPreviewed",id,{"host":host,"selector":selector},request]));
                        } else {
                            emit(&ui, &json!(["cosmeticError",id,"Предпросмотр ничего не скрыл. Проверьте селектор: элементы могли уже быть скрыты или их стили заданы сайтом.",request]));
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        }
                        return;
                    }
                    "cosmeticPick" | "cosmeticList" | "cosmeticAdd" | "cosmeticRemove" => {
                        let Some(generation) = v[3].as_u64() else { return };
                        let problem = |s: &str| emit(&ui, &json!(["cosmeticError",id,s,generation]));
                        let Some(rules) = &mut cosmetic else {
                            problem("Скрытие элементов недоступно в этом режиме.");
                            return;
                        };
                        let Some(view) = pages.get(&id).filter(|_| id == active) else {
                            problem("Сначала откройте нужный сайт в активной вкладке.");
                            return;
                        };
                        let Some(host) = engine::cosmetic_host(view) else {
                            problem("Скрытие элементов доступно только на обычных веб-страницах.");
                            return;
                        };
                        if cmd == "cosmeticPick" {
                            if let Some((tab, prev, _)) = picking.take() {
                                if let Some(other) = pages.get(&tab) { engine::cancel_picker(other, prev); }
                            }
                            let address = view.url().unwrap_or_default();
                            picking = Some((id,generation,address));
                            engine::pick_element(view,&host,id,generation,proxy.clone());
                            return;
                        }
                        if cmd != "cosmeticList" {
                            if v[2]["host"].as_str() != Some(&host) {
                                problem("Активный сайт изменился; откройте панель снова.");
                                return;
                            }
                            let Some(selector) = v[2]["selector"].as_str()
                                .filter(|s| vertune::cosmetic::validate_selector(s)) else {
                                problem("Этот селектор не поддерживается.");
                                return;
                            };
                            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                            // These actions can only come from the trusted shell's IPC.
                            let result = if cmd == "cosmeticAdd" {
                                rules.add(&host, selector)
                            } else {
                                rules.remove(&host, selector)
                            };
                            if result.is_err() {
                                problem("Не удалось сохранить правило или превышен лимит.");
                                return;
                            }
                            selector_update += 1;
                            for p in pages.values().filter(|p| engine::cosmetic_host(p).as_deref() == Some(&host)) {
                                cosmetic_for(p, &engine.policy.borrow(), Some(rules), selector_update);
                            }
                        }
                        emit(&ui,&json!(["cosmeticRules",id,{"host":host,"selectors":rules.selectors(&host)},generation]));
                        return;
                    }
                    "cosmeticCancel" => {
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        if let Some((tab,generation,_)) = &picking {
                            if *tab == id && v[3].as_u64() == Some(*generation) {
                                if let Some(view) = pages.get(tab) { engine::cancel_picker(view,*generation); }
                                emit(&ui, &json!(["cosmeticCancelled",id,null,generation]));
                                picking = None;
                            }
                        }
                        return;
                    }
                    "cosmeticCandidateNative" => {
                        let Some((tab,generation,address)) = &picking else { return };
                        if id == *tab && v[3].as_u64() == Some(*generation) {
                            let canceled = json!(["cosmeticCancelled",id,null,generation]);
                            let valid = id == active && pages.get(&id)
                                .is_some_and(|p| p.url().ok().as_deref() == Some(address));
                            let result = if !valid || v[2].is_null() {
                                canceled
                            } else if v[2] == false {
                                json!(["cosmeticError",id,"Не удалось включить выбор элемента.",generation])
                            } else {
                                json!(["cosmeticCandidate",id,v[2],generation])
                            };
                            picking = None;
                            emit(&ui,&result);
                        }
                        return;
                    }
                    "blocked" => {
                        let Some(request) = v[3].as_u64() else { return };
                        if id != active { return; }
                        let network = engine.blocked(id);
                        if let Some(view) = pages.get(&id).filter(|_| !safe) {
                            let tx = proxy.clone();
                            engine::cosmetic_count(view, Box::new(move |count| {
                                let _ = tx.send_event(json!(["blockingStats", id, {
                                    "network":network,
                                    "automatic":count.and_then(|value| value.as_u64()),
                                }, request]));
                            }));
                        } else {
                            emit(&ui, &json!(["blockingStats", id, {"network":network}, request]));
                        }
                        return;
                    }
                    "incognito" => {
                        if vpn.port.is_some() {
                            emit(&ui,&json!(["failure",0,"В этой версии приватные окна недоступны при включённом VLESS."]));
                            return;
                        }
                        if std::env::current_exe()
                            .and_then(|path| {
                                std::process::Command::new(path).arg("--private").spawn()
                            })
                            .is_err()
                        {
                            emit(&ui, &json!(["failure", 0, "Не удалось открыть окно"]))
                        }
                        return;
                    }
                    "sleepPolicy" if !private && !safe => {
                        sleep_exceptions = v[2].as_array().into_iter().flatten().take(128)
                            .filter_map(Value::as_str)
                            .filter(|host| !host.is_empty() && host.len() <= 253 && host.is_ascii())
                            .map(str::to_owned)
                            .collect();
                        for (&tab, page) in &pages {
                            if !engine::sleep_host(page).is_some_and(|host| sleep_exceptions.contains(&host)) {
                                continue;
                            }
                            if let Some((_, canceled)) = sleep_pending.get_mut(&tab) {
                                *canceled = true;
                            }
                            if suspended.remove(&tab) {
                                engine::resume(page);
                                emit(&ui, &json!(["woke", tab, null]));
                            }
                        }
                        return;
                    }
                    "audioNative" => {
                        if let Some(page) = pages.get(&id) {
                            if v[2].is_boolean() {
                                audio_known.insert(id);
                            } else {
                                audio_known.remove(&id);
                            }
                            if v[2] != false {
                                if let Some((_, canceled)) = sleep_pending.get_mut(&id) {
                                    *canceled = true;
                                }
                                if suspended.remove(&id) {
                                    engine::resume(page);
                                    emit(&ui, &json!(["woke", id, null]));
                                }
                            }
                            emit(&ui, &json!(["tabAudio", id, v[2]]));
                        }
                        return;
                    }
                    "sleep" => {
                        let Some(request) = v[3].as_u64() else { return };
                        let problem = |why: &str| emit(&ui, &json!(["sleeping", id, why, request]));
                        let Some(page) = pages.get(&id) else {
                            problem("stale");
                            return;
                        };
                        if id == active || id == left || suspended.contains(&id)
                            || sleep_loading.contains(&id) || sleep_pending.contains_key(&id)
                        {
                            problem("stale");
                            return;
                        }
                        let Some(host) = engine::sleep_host(page) else {
                            problem("stale");
                            return;
                        };
                        if sleep_exceptions.contains(&host) {
                            problem("site");
                            return;
                        }
                        // Re-read native state even if the UI hasn't received the latest
                        // event. Unknown (e.g. unavailable interface) means leave awake.
                        let audio = engine::playing_audio(page);
                        if !audio_known.contains(&id) || audio != Some(false) {
                            if audio != Some(false) {
                                emit(&ui, &json!(["tabAudio", id, audio]));
                            }
                            problem(if audio == Some(true) { "audio" } else { "runtime" });
                            return;
                        }
                        sleep_pending.insert(id, (request, false));
                        if engine::suspend(page, id, request, proxy.clone()).is_err() {
                            sleep_pending.remove(&id);
                            problem("runtime");
                        }
                        return;
                    }
                    "sleepCompleteNative" => {
                        let Some(&(request, canceled)) = sleep_pending.get(&id) else { return };
                        if v[3].as_u64() != Some(request) {
                            return;
                        }
                        sleep_pending.remove(&id);
                        if let Some(page) = pages.get(&id) {
                            if canceled || id == active || id == left {
                                engine::resume(page);
                                emit(&ui, &json!(["sleeping", id, "stale", request]));
                            } else if v[2] == true {
                                suspended.insert(id);
                                emit(&ui, &json!(["sleeping", id, true, request]));
                            } else {
                                emit(&ui, &json!(["sleeping", id, "runtime", request]));
                            }
                        }
                        return;
                    }
                    "memory" => {
                        emit(
                            &ui,
                            &json!([
                                "memory",
                                0,
                                engine::memory(&ui, pages.values().next().or(manager.as_ref()))
                            ]),
                        );
                        return;
                    }
                    "fetch" => {
                        if vpn.blocked() {
                            emit(&ui,&json!(["failure",0,"VLESS недоступен. Загрузка не начата."]));
                            return;
                        }
                        if network::web(arg)
                            && direct
                                .iter()
                                .filter(|d| {
                                    matches!(d.info()["status"].as_str(), Some("active" | "paused"))
                                })
                                .count()
                                < 4
                        {
                            direct.push(jobs::Direct::start(
                                arg.into(),
                                direct.len() as u64,
                                &rt,
                                proxy.clone(),
                                if private || safe || vpn.port.is_some() { None } else { v[3].as_u64() },
                                vpn.port,
                            ))
                        } else {
                            if v[3].is_number() {
                                emit(&ui, &json!(["refreshJobs", 0, null, v[3]]));
                            }
                            emit(
                                &ui,
                                &json!([
                                    "failure",
                                    0,
                                    "Проверьте ссылку. Одновременно доступно 4 загрузки."
                                ]),
                            )
                        }
                        return;
                    }
                    "directResult" => {
                        if let Some(job) = direct.get_mut(id as usize) {
                            job.finish(&v[2]);
                            emit(&ui, &json!(["refreshJobs", 0, v[3], v[4]]))
                        }
                        return;
                    }
                    "downloadList" => {
                        let mut items = engine.list_downloads();
                        items.extend(direct.iter().map(jobs::Direct::info));
                        emit(&ui, &json!(["jobs", 0, items]));
                        return;
                    }
                    "control" => {
                        let key = v[2]["id"].as_str().unwrap_or("");
                        let action = v[2]["action"].as_str().unwrap_or("");
                        if let Some(i) = key.strip_prefix('d').and_then(|s| s.parse::<usize>().ok())
                        {
                            if let Some(j) = direct.get(i) {
                                j.control(action)
                            }
                        } else if let Some(i) =
                            key.strip_prefix('w').and_then(|s| s.parse::<usize>().ok())
                        {
                            engine.manage(i, action)
                        }
                        return;
                    }
                    "openFolder" => {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(jobs::folder())
                            .spawn();
                        return;
                    }
                    "share" if !private && !safe && !syncing => {
                        syncing = true;
                        let dir = v[2]["dir"].as_str().unwrap_or("").to_string();
                        let data = v[2]["data"].clone();
                        let tx = proxy.clone();
                        rt.spawn_blocking(move || {
                            let message = match vertune::sharing::sync(&dir, data) {
                                Ok(snapshot) => json!(["shared", 0, snapshot]),
                                Err(e) => json!(["shared", 0, null, e]),
                            };
                            let _ = tx.send_event(message);
                        });
                        return;
                    }
                    "shared" => {
                        syncing = false;
                        emit(&ui, &v);
                        return;
                    }
                    "inspect" if !private && !safe => {
                        let path = std::path::Path::new(arg);
                        let file = path.join("manifest.json");
                        let manifest = if path.is_absolute()
                            && file.metadata().is_ok_and(|m| m.len() < 1_000_000)
                        {
                            std::fs::read(file)
                                .ok()
                                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        } else {
                            None
                        };
                        if let Some(m) = manifest {
                            emit(
                                &ui,
                                &json!(["manifest",0,{"path":arg,"name":m["name"],"permissions":m["permissions"],"hosts":m["host_permissions"],"scripts":m["content_scripts"].as_array().map(|rows|rows.iter().map(|x|x["matches"].clone()).collect::<Vec<_>>())}]),
                            );
                        } else {
                            emit(
                                &ui,
                                &json!([
                                    "failure",
                                    0,
                                    "Укажите полный путь к папке с manifest.json."
                                ]),
                            )
                        }
                        return;
                    }
                    "extension" if !private && !safe => {
                        if vpn.port.is_some() {
                            emit(&ui,&json!(["failure",0,"Расширения недоступны в экспериментальном профиле VLESS."]));
                            return;
                        }
                        if manager.is_none() && pages.is_empty() {
                            manager = WebViewBuilder::with_web_context(&mut ctx)
                                .with_additional_browser_args("")
                                .with_browser_extensions_enabled(true)
                                .with_focused(false)
                                .with_visible(false)
                                .build_as_child(&window)
                                .ok();
                        }
                        if !pages
                            .values()
                            .next()
                            .or(manager.as_ref())
                            .is_some_and(|p| engine.ext(p, &v[2], proxy.clone()).is_ok())
                        {
                            emit(
                                &ui,
                                &json!([
                                    "failure",
                                    0,
                                    "Расширения недоступны. Проверьте версию WebView2."
                                ]),
                            )
                        }
                        return;
                    }
                    "done" => {
                        sleep_loading.remove(&id);
                        if id == active || id == left {
                            drawer_watch.rearm(id, &pages, &proxy);
                        }
                        if let Some(p) = pages.get(&id) {
                            if !safe {
                                selector_update += 1;
                                cosmetic_for(p, &engine.policy.borrow(), cosmetic.as_ref(), selector_update);
                            }
                            let tx = proxy.clone();
                            let _ = p.evaluate_script_with_callback(
                                "document.querySelector('meta[name=theme-color]')?.content||''",
                                move |s| {
                                    if let Ok(color) = serde_json::from_str::<String>(&s) {
                                        if color.len() <= 32 {
                                            let _ = tx.send_event(json!(["tint", id, color]));
                                        }
                                    }
                                },
                            );
                        }
                        emit(&ui, &v);
                        return;
                    }
                    "start" => {
                        if pages.contains_key(&id) {
                            sleep_loading.insert(id);
                            if let Some((_, canceled)) = sleep_pending.get_mut(&id) {
                                *canceled = true;
                            }
                        }
                        drawer_watch.stop(id, &pages);
                        clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, Some(id));
                        if picking.as_ref().is_some_and(|(tab,_,_)| *tab == id) {
                            if let Some((tab,generation,_)) = picking.take() {
                                if let Some(view) = pages.get(&tab) { engine::cancel_picker(view,generation); }
                                emit(&ui,&json!(["cosmeticCancelled",tab,null,generation]));
                            }
                        }
                        emit(&ui,&v);
                        return;
                    }
                    "blockingStats" | "tint" | "title" | "popup" | "failure" | "download" | "downloadStarted" | "icon"
                    | "extensions" | "extChange" => {
                        emit(&ui, &v);
                        return;
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        if let Some(reload) = vpn_reset {
            drawer_watch.reset(&pages);
            clear_cosmetic_preview(&mut preview, &mut preview_generation, &pages, None);
            picking = None;
            for &id in pages.keys() { engine.forget_view(id); }
            pages.clear();
            manager = None;
            for task in favicon_tasks.drain(..) { task.abort(); }
            for job in &direct {
                if matches!(job.info()["status"].as_str(),Some("active"|"paused")) { job.control("cancel"); }
            }
            for item in engine.list_downloads() {
                if matches!(item["status"].as_str(),Some("active"|"paused")) {
                    if let Some(i) = item["id"].as_str().and_then(|i|i.strip_prefix('w')).and_then(|i|i.parse().ok()) {
                        engine.manage(i,"cancel");
                    }
                }
            }
            if vpn.port.is_none() { vpn_context = None; }
            client = network::client_with_proxy(vpn.port);
            sleep_loading.clear();
            sleep_pending.clear();
            audio_known.clear();
            suspended.clear();
            left = 0;
            emit(&ui,&json!(["vpnResetTabs",0,{"reload":reload,"blocked":vpn.blocked()}]));
        }
        if old != active || old_left != left {
            for tab in [active, left] {
                if let Some((_, canceled)) = sleep_pending.get_mut(&tab) {
                    *canceled = true;
                }
                suspended.remove(&tab);
            }
            if old != active && old != left {
                drawer_watch.stop(old, &pages);
            }
            if old_left != active && old_left != left {
                drawer_watch.stop(old_left, &pages);
            }
            drawer_watch.arm(active, &pages, &proxy);
            drawer_watch.arm(left, &pages, &proxy);
        }
        if active != old {
            if let Some(p) = pages.get(&old) {
                let _ = p.set_visible(false);
                let _ = p.set_memory_usage_level(MemoryUsageLevel::Low);
            }
            if let Some(p) = pages.get(&active) {
                let _ = p.set_memory_usage_level(MemoryUsageLevel::Normal);
            }
        }
        if old_left != 0 && old_left != left && old_left != active {
            if let Some(p) = pages.get(&old_left) {
                let _ = p.set_visible(false);
                let _ = p.set_memory_usage_level(MemoryUsageLevel::Low);
            }
        }
        if let Some(p) = pages.get(&left) {
            engine::resume(p);
            let _ = p.set_memory_usage_level(MemoryUsageLevel::Normal);
            let _ = p.set_visible(true);
        }
        native::layout(
            &window,
            &ui,
            pages.get(&active),
            drawer,
            pages.get(&left),
            vertical,
            left_sidebar,
        );
        if let Some(p) = pages.get(&active) {
            let _ = p.set_visible(true);
        } else {
            let _ = ui.focus();
        }
    };
    events.run(handler)
}
