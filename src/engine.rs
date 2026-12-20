use crate::Proxy;
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, Result, HSTRING, PWSTR},
    Win32::{
        Foundation::{CloseHandle, BOOL},
        System::{ProcessStatus::*, Threading::*},
    },
};
use wry::{WebView, WebViewExtWindows};
#[derive(Default, Clone)]
pub struct Engine {
    pub policy: Rc<RefCell<Value>>,
    blocked_by_view: Rc<RefCell<HashMap<u64, Rc<Cell<usize>>>>>,
    pub downloads: Rc<RefCell<Vec<ICoreWebView2DownloadOperation>>>,
    pub extensions: Rc<RefCell<HashMap<String, ICoreWebView2BrowserExtension>>>,
}
fn core(p: &WebView) -> Result<ICoreWebView2> {
    unsafe { p.controller().CoreWebView2() }
}
fn audio_state(c: ICoreWebView2) -> Option<bool> {
    unsafe {
        let c = c.cast::<ICoreWebView2_8>().ok()?;
        let mut playing = BOOL::default();
        c.IsDocumentPlayingAudio(&mut playing).ok()?;
        Some(playing.as_bool())
    }
}
pub fn playing_audio(p: &WebView) -> Option<bool> {
    core(p).ok().and_then(audio_state)
}
pub fn watch_audio(p: &WebView, id: u64, tx: Proxy) {
    // The WebView owns the callback. Do not retain a COM WebView reference in it.
    let events = tx.clone();
    let result = core(p).and_then(|c| c.cast::<ICoreWebView2_8>()).and_then(|c| unsafe {
        c.add_IsDocumentPlayingAudioChanged(
            &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
                let _ = events.send_event(json!(["audioNative", id, sender.and_then(audio_state)]));
                Ok(())
            })),
            &mut Default::default(),
        )
    });
    let _ = tx.send_event(json!(["audioNative", id, result.ok().and_then(|_| playing_audio(p))]));
}
pub fn sleep_host(p: &WebView) -> Option<String> {
    let url = url::Url::parse(&p.url().ok()?).ok()?;
    matches!(url.scheme(), "http" | "https")
        .then(|| url.host_str().map(|s| s.trim_end_matches('.').to_ascii_lowercase()))
        .flatten()
        .filter(|s| !s.is_empty())
}
pub fn suspend(p: &WebView, id: u64, request: u64, tx: Proxy) -> Result<()> {
    unsafe {
        core(p)?
            .cast::<ICoreWebView2_3>()?
            .TrySuspend(&TrySuspendCompletedHandler::create(Box::new(
                move |result, ok| {
                    let _ = tx.send_event(json!(["sleepCompleteNative", id, ok && result.is_ok(), request]));
                    Ok(())
                },
            )))
    }
}
pub fn resume(p: &WebView) {
    unsafe {
        if let Ok(c) = core(p).and_then(|v| v.cast::<ICoreWebView2_3>()) {
            let _ = c.Resume();
        }
    }
}
// A worker can be routed to any view in its profile. This engine registers
// document filters per view, not worker filters: otherwise the same worker
// event can be counted more than once or use the wrong site's exception.
fn install_document_filter(c: &ICoreWebView2) -> Result<()> {
    unsafe {
        if let Ok(modern) = c.cast::<ICoreWebView2_22>() {
            if modern
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
                )
                .is_ok()
            {
                return Ok(());
            }
        }
        // Older runtimes can still apply the original document filter.
        c.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
    }
}

fn web_origin(address: &str) -> Option<String> {
    let url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

fn allow_exception(exceptions: &[Value], source: Option<&str>, destination: Option<&str>) -> bool {
    if exceptions.is_empty() {
        return false;
    }
    // Never block a request that could belong to an excluded site while its
    // top-level origin is unavailable (e.g. at the start of navigation).
    let Some(source) = source.and_then(web_origin) else {
        return true;
    };
    exceptions.iter().any(|entry| entry.as_str() == Some(&source))
        || destination.and_then(web_origin).is_some_and(|origin|
            exceptions.iter().any(|entry| entry.as_str() == Some(&origin)))
}

#[cfg(test)]
mod adblock_tests {
    use super::*;

    #[test]
    fn exemption_is_exact_and_fails_open_when_source_is_unknown() {
        let exceptions = [json!("https://example.test:444")];
        assert!(!allow_exception(&[], None, None));
        assert!(allow_exception(&exceptions, None, None));
        assert!(allow_exception(&exceptions, Some("about:blank"), None));
        assert!(allow_exception(&exceptions, Some("https://example.test:444/with/path"), None));
        assert!(!allow_exception(&exceptions, Some("https://example.test"), None));
        assert!(!allow_exception(&exceptions, Some("https://xyz.example.test:444"), None));
        assert!(allow_exception(&exceptions, Some("https://old.test"), Some("https://example.test:444/new")));
        assert!(!allow_exception(&exceptions, Some("https://old.test"), Some("http://example.test:444/new")));
    }
}

impl Engine {
    pub fn blocked(&self, tab: u64) -> usize {
        self.blocked_by_view.borrow().get(&tab).map_or(0, |count| count.get())
    }
    pub fn forget_view(&self, tab: u64) {
        self.blocked_by_view.borrow_mut().remove(&tab);
    }

    pub fn attach(&self, p: &WebView, private: bool, tab: u64, tx: Proxy) -> Result<()> {
        unsafe {
            let c = core(p)?;
            if private {
                let profile = c.cast::<ICoreWebView2_13>()?.Profile()?;
                let mut inc = BOOL::default();
                profile.IsInPrivateModeEnabled(&mut inc)?;
                if !inc.as_bool() {
                    return Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_FAIL,
                    ));
                }
            }
            let mut token = Default::default();
            let policy = self.policy.clone();
            let tab_count = Rc::new(Cell::new(0usize));
            let count = tab_count.clone();
            let env = c.cast::<ICoreWebView2_2>()?.Environment()?;
            install_document_filter(&c)?;
            c.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    let policy = policy.borrow();
                    if policy["block"] == false {
                        return Ok(());
                    }
                    let Some(args) = args else { return Ok(()) };
                    if let Ok(extended) = args.cast::<ICoreWebView2WebResourceRequestedEventArgs2>() {
                        let mut kind = COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_NONE;
                        if extended.RequestedSourceKind(&mut kind).is_err()
                            || kind != COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT
                        {
                            return Ok(());
                        }
                    }
                    let mut raw = PWSTR::null();
                    if args.Request().and_then(|req| req.Uri(&mut raw)).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(raw);
                    if !url::Url::parse(&uri).is_ok_and(|url| vertune::network::ad_request(&url))
                    {
                        return Ok(());
                    }
                    if let Some(exceptions) = policy["exceptions"].as_array().filter(|v| !v.is_empty()) {
                        let source = sender.and_then(|view| {
                            let mut raw = PWSTR::null();
                            view.Source(&mut raw).ok()?;
                            Some(take_pwstr(raw))
                        });
                        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                        // For navigation, Source can still name the prior page.
                        // Also preserve an exact exception on the destination.
                        let destination = (args.ResourceContext(&mut context).is_ok()
                            && context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT)
                            .then_some(uri.as_str());
                        if allow_exception(exceptions, source.as_deref(), destination) {
                            return Ok(());
                        }
                    }
                    args.SetResponse(&env.CreateWebResourceResponse(
                        None,
                        204,
                        w!("No Content"),
                        // This synthetic response never contacts the blocked host.
                        // Deny cross-origin consumption, rather than reporting an opaque success.
                        w!("Cache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin"),
                    )?)?;
                    count.set(count.get().saturating_add(1));
                    Ok(())
                })),
                &mut token,
            )?;
            let permissions = self.policy.clone();
            c.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        let mut k = Default::default();
                        a.PermissionKind(&mut k)?;
                        let key = match k {
                            COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
                            COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "mic",
                            COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "geo",
                            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notifications",
                            COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
                            _ => return Ok(()),
                        };
                        let mut raw = PWSTR::null();
                        a.Uri(&mut raw)?;
                        if let Ok(url) = url::Url::parse(&take_pwstr(raw)) {
                            let origin = url.origin().ascii_serialization();
                            let settings = permissions.borrow();
                            let rule = &settings["sites"][&origin][key];
                            if let Ok(a3) = a.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                                a3.SetSavesInProfile(false)?;
                            }
                            if rule == "deny" {
                                a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?
                            } else if rule == "allow" && url.scheme() == "https" {
                                a.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let downloads = self.downloads.clone();
            c.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, a| {
                    if let Some(a) = a {
                        downloads.borrow_mut().push(a.DownloadOperation()?);
                        // Hide only the runtime's default UI. The download,
                        // save path, and completion event remain unchanged.
                        let _ = a.SetHandled(true);
                        let mut cancelled = BOOL::default();
                        if a.Cancel(&mut cancelled).is_ok() && !cancelled.as_bool() {
                            let _ = tx.send_event(json!(["downloadStarted",tab,null]));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            self.blocked_by_view.borrow_mut().insert(tab, tab_count);
            Ok(())
        }
    }
    pub fn list_downloads(&self) -> Vec<Value> {
        unsafe {
            self.downloads.borrow().iter().enumerate().map(|(i,op)|{
 let(mut got,mut total,mut state,mut path,mut can)=(0,0,Default::default(),PWSTR::null(),BOOL::default());
 let _=op.BytesReceived(&mut got);let _=op.TotalBytesToReceive(&mut total);
 let _=op.ResultFilePath(&mut path);let _=op.CanResume(&mut can);
 let status=match op.State(&mut state){
 Ok(()) if state==COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS=>"active",
 Ok(()) if state==COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED=>"complete",
 _ if can.as_bool()=>"paused",_=>"stopped"
 };
 let path=take_pwstr(path);
 json!({"id":format!("w{i}"),"bytes":got,"total":total,"path":path,"status":status})
 }).collect()
        }
    }
    pub fn manage(&self, id: usize, action: &str) {
        if let Some(op) = self.downloads.borrow().get(id) {
            unsafe {
                let _ = match action {
                    "pause" => op.Pause(),
                    "resume" => op.Resume(),
                    "cancel" => op.Cancel(),
                    _ => return,
                };
            }
        }
    }
    pub fn ext(&self, p: &WebView, req: &Value, tx: Proxy) -> Result<()> {
        unsafe {
            let profile = core(p)?
                .cast::<ICoreWebView2_13>()?
                .Profile()?
                .cast::<ICoreWebView2Profile7>()?;
            let map = self.extensions.clone();
            let sender = tx.clone();
            let notify = move |r: Result<()>| {
                let _ = tx.send_event(json!(["extChange", 0, r.is_ok()]));
                Ok(())
            };
            match req["action"].as_str().unwrap_or("list"){
 "add"=>{
 let path=HSTRING::from(req["path"].as_str().unwrap_or(""));
 profile.AddBrowserExtension(&path,&ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move|r,_|notify(r))))
 }
 "toggle"|"remove"=>{
 let map=map.borrow();let ext=map.get(req["id"].as_str().unwrap_or("")).ok_or_else(||windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG))?;
 if req["action"]=="remove"{ext.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(notify)))}
 else{ext.Enable(req["enabled"]==true,&BrowserExtensionEnableCompletedHandler::create(Box::new(notify)))}
 }
 _=>{
 profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move|_,list|{
 let mut items=vec![];
 if let Some(list)=list{
 map.borrow_mut().clear();
 let mut n=0;list.Count(&mut n)?;
 for i in 0..n{
 let ext=list.GetValueAtIndex(i)?;
 let(mut id,mut name,mut enabled)=(PWSTR::null(),PWSTR::null(),BOOL::default());
 ext.Id(&mut id)?;let id=take_pwstr(id);
 ext.Name(&mut name)?;ext.IsEnabled(&mut enabled)?;
 items.push(json!({"id":id,"name":take_pwstr(name),"enabled":enabled.as_bool()}));
 map.borrow_mut().insert(id,ext);
 }
 let _=sender.send_event(json!(["extensions",0,items]));
 }else{let _=sender.send_event(json!(["failure",0,"Список расширений недоступен."]));}
 Ok(())
 })))
 }
 }
        }
    }
}

pub fn memory(ui: &WebView, other: Option<&WebView>) -> Value {
    let mut pids = HashSet::from([std::process::id()]);
    unsafe {
        for p in std::iter::once(ui).chain(other) {
            let Ok(info) = core(p)
                .and_then(|c| c.cast::<ICoreWebView2_2>())
                .and_then(|c| c.Environment())
                .and_then(|e| e.cast::<ICoreWebView2Environment8>())
                .and_then(|e| e.GetProcessInfos())
            else {
                continue;
            };
            let mut n = 0;
            let _ = info.Count(&mut n);
            for i in 0..n {
                if let Ok(item) = info.GetValueAtIndex(i) {
                    let mut pid = 0;
                    if item.ProcessId(&mut pid).is_ok() {
                        pids.insert(pid as u32);
                    }
                }
            }
        }
        let (mut bytes, mut count) = (0usize, 0);
        for pid in pids {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) {
                let mut m = PROCESS_MEMORY_COUNTERS::default();
                let len = std::mem::size_of_val(&m) as u32;
                if GetProcessMemoryInfo(h, &mut m, len).is_ok() {
                    bytes += m.WorkingSetSize;
                    count += 1;
                }
                let _ = CloseHandle(h);
            }
        }
        json!({"bytes":bytes,"processes":count})
    }
}

// No content IPC is installed. The browser, not the web page, owns the host
// and starts scripts in a named isolated context for the top-level frame.
const PICKER_JS: &str = include_str!("element_picker.js");
type ProtocolDone = Box<dyn FnOnce(Option<Value>)>;

fn cdp(c: &ICoreWebView2, method: &str, data: Value, done: ProtocolDone) {
    let done = Rc::new(RefCell::new(Some(done)));
    let callback = done.clone();
    let result = unsafe {
        c.CallDevToolsProtocolMethod(
            &HSTRING::from(method),
            &HSTRING::from(data.to_string()),
            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, raw| {
                let v = code.ok().and_then(|_| serde_json::from_str::<Value>(&raw).ok());
                if let Some(done) = callback.borrow_mut().take() {
                    done(v);
                }
                Ok(())
            })),
        )
    };
    if result.is_err() {
        if let Some(done) = done.borrow_mut().take() { done(None); }
    }
}

fn isolated(p: &WebView, expression: String, wait: bool, done: ProtocolDone) {
    let Ok(c) = core(p) else { done(None); return };
    let next = c.clone();
    cdp(&c, "Page.getFrameTree", json!({}), Box::new(move |v| {
        let Some(v) = v else { done(None); return };
        let Some(frame) = v["frameTree"]["frame"]["id"].as_str() else { done(None); return };
        let next2 = next.clone();
        cdp(&next, "Page.createIsolatedWorld",
            json!({"frameId":frame,"worldName":"VertuneCosmetic"}),
            Box::new(move |v| {
                let Some(context) = v.and_then(|v| v["executionContextId"].as_u64()) else { done(None); return };
                cdp(&next2, "Runtime.evaluate", json!({
                    "contextId":context,"expression":expression,"awaitPromise":wait,"returnByValue":true
                }), Box::new(move |v| {
                    done(v.filter(|v| v.get("exceptionDetails").is_none())
                        .map(|v| v["result"]["value"].clone()));
                }));
            }));
    }));
}
pub fn cosmetic_host(p: &WebView) -> Option<String> {
    let address = p.url().ok()?;
    let u = url::Url::parse(&address).ok()?;
    if !matches!(u.scheme(), "http" | "https") { return None; }
    vertune::cosmetic::normalize_host(u.host_str()?)
}
pub fn pick_element(p: &WebView, host: &str, id: u64, generation: u64, tx: Proxy) {
    let args = json!({"host":host,"generation":generation});
    let expression = format!("{PICKER_JS}({args})");
    let host = host.to_owned();
    let _ = p.focus();
    isolated(p, expression, true, Box::new(move |value| {
        let data = match value {
            Some(Value::String(s)) if vertune::cosmetic::validate_selector(&s) =>
                json!(["cosmeticCandidateNative",id,{"host":host,"selector":s},generation]),
            None => json!(["cosmeticCandidateNative",id,false,generation]),
            _ => json!(["cosmeticCandidateNative",id,null,generation]),
        };
        let _ = tx.send_event(data);
    }));
}
pub fn cancel_picker(p: &WebView, generation: u64) {
    let expression = format!(r#"(() => {{
        const state = globalThis.__vertunePicker;
        if (!state || state.generation <= {generation}) {{
            state?.finish(null);
            globalThis.__vertunePicker={{generation:{generation},finish:()=>{{}}}};
        }}
    }})()"#);
    isolated(p, expression, false, Box::new(|_| {}));
}
const AUTOMATIC_COSMETIC: &str = include_str!("automatic_cosmetic.txt");

pub fn apply_cosmetic(
    p: &WebView, host: &str, origin: &str, selectors: &[String], automatic: bool, generation: u64,
) {
    let automatic: Vec<_> = if automatic {
        AUTOMATIC_COSMETIC.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).collect()
    } else {
        Vec::new()
    };
    let args = json!({"host":host,"origin":origin,"selectors":selectors,"automatic":automatic,"generation":generation});
    let expression = format!(r#"(({{host,selectors,generation,automatic=[],origin}}) => {{
        // A delayed callback must not bypass an exception on a different port or scheme.
        if (location.origin !== origin || location.hostname.toLowerCase().replace(/\.$/, '') !== host
            || (globalThis.__vertuneRules?.generation ?? -1) > generation) return;
        const old = globalThis.__vertuneRules?.sheet;
        const adopted = document.adoptedStyleSheets.filter(sheet => sheet !== old);
        let sheet = null;
        const appliedAutomatic = [];
        if (selectors.length || automatic.length) {{
            sheet = new CSSStyleSheet();
            // Layered !important wins over unlayered author CSS without
            // editing inline styles or moving DOM nodes.
            let target = sheet;
            try {{ sheet.insertRule('@layer {{}}'); target = sheet.cssRules[0]; }} catch {{}}
            // The browser's CSS engine matches these markers on later inserts
            // and attribute changes too; avoid a per-page mutation observer.
            for (const s of automatic) {{
                try {{
                    target.insertRule(s + '{{display:none!important}}');
                    appliedAutomatic.push(s);
                }} catch {{}}
            }}
            for (const s of selectors) {{
                // Rust has already checked a bounded cosmetic-only grammar.
                // Selector is passed as JSON and this fixed rule cannot load resources.
                try {{ target.insertRule(s + '{{display:none!important}}'); }} catch {{}}
            }}
            adopted.push(sheet);
        }}
        document.adoptedStyleSheets = adopted;
        globalThis.__vertuneRules = {{sheet,generation,automatic:appliedAutomatic.join(',')}};
    }})({args})"#);
    isolated(p, expression, false, Box::new(|_| {}));
}

pub fn cosmetic_count(p: &WebView, done: Box<dyn FnOnce(Option<Value>)>) {
    // Only the open shield polls. Return a number from the top-level document;
    // no selector, URL, page content, or browsing event is logged.
    let expression = r#"(() => {
        const rules = globalThis.__vertuneRules;
        if (!rules?.automatic || !document.adoptedStyleSheets.includes(rules.sheet)) return 0;
        return document.querySelectorAll(rules.automatic).length;
    })()"#;
    isolated(p, expression.to_owned(), false, done);
}

pub fn preview_cosmetic(
    p: &WebView,
    host: &str,
    address: &str,
    selector: &str,
    generation: u64,
    request: u64,
    tab: u64,
    tx: Proxy,
) {
    let args = json!({"host":host,"address":address,"selector":selector,"generation":generation});
    let expression = format!(r#"(({{host,address,selector,generation}}) => {{
        if (location.href !== address || location.hostname.toLowerCase().replace(/\.$/, '') !== host
            || (globalThis.__vertunePreview?.generation ?? -1) >= generation) return false;
        const old = globalThis.__vertunePreview?.sheet;
        const adopted = document.adoptedStyleSheets.filter(sheet => sheet !== old);
        globalThis.__vertunePreview = {{sheet:null,generation}};
        document.adoptedStyleSheets = adopted;
        const matches = document.querySelectorAll(selector);
        // Avoid forcing style/layout for an unreasonably large selection.
        if (!matches.length || matches.length > 4096) return false;
        const rendered = Array.from(matches).filter(node => {{
            const display = getComputedStyle(node).display;
            if (display === 'none') return false;
            if (display !== 'contents') return node.getClientRects().length > 0;
            const range = document.createRange();
            range.selectNodeContents(node);
            return range.getClientRects().length > 0;
        }});
        if (!rendered.length) return false;
        // The native side validated a bounded cosmetic-only selector. The
        // fixed declaration cannot fetch resources or affect the saved sheet.
        const sheet = new CSSStyleSheet();
        let target = sheet;
        try {{ sheet.insertRule('@layer {{}}'); target = sheet.cssRules[0]; }} catch {{}}
        target.insertRule(selector + '{{display:none!important}}');
        document.adoptedStyleSheets = [...adopted, sheet];
        let hidden = false;
        try {{
            hidden = rendered.every(node => getComputedStyle(node).display === 'none');
        }} finally {{
            // A site may still have higher-priority styles, e.g. inline !important.
            // A failed preview must not leave the elements it did hide modified.
            if (!hidden) document.adoptedStyleSheets = adopted;
        }}
        if (!hidden) return false;
        globalThis.__vertunePreview = {{sheet,generation}};
        if (!globalThis.__vertunePreviewLifecycle) {{
            globalThis.__vertunePreviewLifecycle = true;
            addEventListener('pagehide', () => {{
                const current = globalThis.__vertunePreview;
                if (current?.sheet) {{
                    document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== current.sheet);
                    globalThis.__vertunePreview = {{sheet:null,generation:current.generation}};
                }}
            }});
        }}
        return true;
    }})({args})"#);
    isolated(p, expression, false, Box::new(move |v| {
        let ok = v == Some(Value::Bool(true));
        let _ = tx.send_event(json!(["cosmeticPreviewNative",tab,ok,request,generation]));
    }));
}

pub fn clear_cosmetic_preview(p: &WebView, generation: u64) {
    let expression = format!(r#"(() => {{
        const current = globalThis.__vertunePreview;
        if ((current?.generation ?? -1) > {generation}) return;
        if (current?.sheet) {{
            document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== current.sheet);
        }}
        globalThis.__vertunePreview = {{sheet:null,generation:{generation}}};
    }})()"#);
    isolated(p, expression, false, Box::new(|_| {}));
}

/// Observe native clicks without placing an overlay over a site or installing
/// a content IPC bridge. The top-level page's default event action is untouched.
pub fn watch_drawer_outside(p: &WebView, tab: u64, generation: u64, tx: Proxy) {
    let Ok(address) = p.url() else { return };
    let args = json!({"address":address,"generation":generation});
    let expression = format!(r#"(({{address,generation}}) => {{
        if (location.href !== address || !['https:', 'http:'].includes(location.protocol)) return false;
        const old = globalThis.__vertuneDrawerOutside;
        if ((old?.generation ?? -1) >= generation) return false;
        old?.finish(false);
        return new Promise(resolve => {{
            const finish = clicked => {{
                removeEventListener('pointerdown', press, true);
                removeEventListener('pagehide', leave, true);
                if (globalThis.__vertuneDrawerOutside?.generation === generation)
                    globalThis.__vertuneDrawerOutside = {{generation,finish:()=>{{}}}};
                resolve(clicked);
            }};
            const leave = () => finish(false);
            const press = event => {{
                if (event.isTrusted && event.pointerType === 'mouse' && event.button === 0)
                    finish(location.href === address);
            }};
            globalThis.__vertuneDrawerOutside = {{generation,finish}};
            addEventListener('pointerdown', press, {{capture:true, passive:true}});
            addEventListener('pagehide', leave, {{capture:true, once:true}});
        }});
    }})({args})"#);
    isolated(p, expression, true, Box::new(move |v| {
        if v == Some(Value::Bool(true)) {
            let _ = tx.send_event(json!(["drawerOutsideNative",tab,null,generation]));
        }
    }));
}

pub fn cancel_drawer_outside(p: &WebView, generation: u64) {
    let expression = format!(r#"(() => {{
        const old = globalThis.__vertuneDrawerOutside;
        if ((old?.generation ?? -1) > {generation}) return;
        old?.finish(false);
        globalThis.__vertuneDrawerOutside = {{generation:{generation},finish:()=>{{}}}};
    }})()"#);
    isolated(p, expression, false, Box::new(|_| {}));
}
