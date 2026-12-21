//! Vertune's optional Xray integration. No fetching, config files, or OS proxy changes.

use crate::vless_subscription::Endpoint;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouteMode {
    DomesticDirect,
    DomesticTunnel,
    AllTunnel,
}

const TUNNEL: &str = "vertune-tunnel";
const DIRECT: &str = "vertune-direct";
const HTTP_IN: &str = "vertune-http";

fn domain_match(suffix: &str) -> String {
    // All suffixes passed here have already been normalized and restricted to DNS label
    // characters. Match label boundaries, including fully qualified names ending in '.'.
    format!("regexp:(?i)(^|[.]){}[.]?$", suffix.replace('.', "[.]"))
}

fn normalize_suffix(input: &str) -> Result<String, &'static str> {
    const BAD_DOMAIN: &str = "Use a valid domain for each direct-routing exception.";
    let input = input.trim();
    let input = input.strip_prefix("*.").or_else(|| input.strip_prefix('.')).unwrap_or(input);
    let input = input.strip_suffix('.').unwrap_or(input);
    // Don't treat a URL, an IP, or escaped URL syntax as a domain exception.
    if input.bytes().any(|b| matches!(b, b'%' | b'/' | b'\\' | b':' | b'@' | b'#' | b'?' | b'[' | b']'))
    {
        return Err(BAD_DOMAIN);
    }
    let Ok(url::Host::Domain(host)) = url::Host::parse(input) else {
        return Err(BAD_DOMAIN);
    };
    let host = host.to_ascii_lowercase();
    if host.len() > 253
        || !host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(BAD_DOMAIN);
    }
    Ok(host)
}

pub fn make_config(
    endpoint: &Endpoint,
    port: u16,
    mode: RouteMode,
    direct_domains: &[String],
) -> Result<Value, &'static str> {
    if port < 1024 || endpoint.port == 0 {
        return Err("Choose a valid local proxy port and server port.");
    }
    if !matches!(endpoint.security.as_str(),"tls"|"reality") {
        return Err("Vertune supports only certificate-verified TLS for this proxy.");
    }
    if direct_domains.len() > 40 {
        return Err("Use at most 40 direct-routing exceptions.");
    }

    let flow = endpoint.flow.as_deref().unwrap_or("");
    let mut tls = json!({ "minVersion": if flow.is_empty() { "1.2" } else { "1.3" } });
    if let Some(server_name) = &endpoint.server_name {
        // Only a DNS name from the validated endpoint; do not copy any trust overrides.
        // In particular, Xray's special FromMitM sentinel must never be selectable.
        let name = normalize_suffix(server_name)?;
        if name == "frommitm" {
            return Err("Choose a valid TLS server name.");
        }
        tls["serverName"] = json!(name);
    } else if let Ok(ip) = endpoint.host.parse::<std::net::IpAddr>() {
        // Use IP SAN verification for an IP-literal endpoint without a supplied SNI.
        tls["serverName"] = json!(match ip {
            std::net::IpAddr::V4(_) => ip.to_string(),
            std::net::IpAddr::V6(_) => format!("[{ip}]"),
        });
    }
    // Xray's normal trust roots and certificate/hostname checks remain enabled.
    let stream = if endpoint.security == "reality" {
        use crate::vless_subscription::{valid_reality_key, valid_reality_short_id, valid_reality_fingerprint};
        let r = endpoint.reality.as_ref().ok_or("Missing REALITY client settings.")?;
        let name=endpoint.server_name.as_deref().ok_or("Missing REALITY server name.")?;
        let name=normalize_suffix(name)?;
        if endpoint.transport != "tcp" || !name.contains('.') || !matches!(flow,""|"xtls-rprx-vision")
            || !valid_reality_key(&r.key) || !valid_reality_short_id(&r.short_id)
            || !valid_reality_fingerprint(&r.fingerprint) {
            return Err("Unsupported REALITY transport settings.");
        }
        json!({"network":"raw","security":"reality","realitySettings":{
            "serverName":name,"password":r.key,"shortId":r.short_id,
            "fingerprint":r.fingerprint,"spiderX":"/","show":false
        }})
    } else { match (endpoint.transport.as_str(), flow) {
        ("tcp", "" | "xtls-rprx-vision") => json!({
            "network": "raw",
            "security": "tls",
            "tlsSettings": tls,
        }),
        ("ws", "") => {
            let path = endpoint.path.as_deref().unwrap_or("/");
            if !path.starts_with('/') || path.starts_with("//") {
                return Err("The WebSocket proxy requires a relative path starting with '/'.");
            }
            tls["alpn"] = json!(["http/1.1"]);
            let mut ws = json!({"path": path});
            if let Some(host) = &endpoint.host_header {
                ws["host"] = json!(host);
            }
            json!({
                "network": "websocket",
                "security": "tls",
                "tlsSettings": tls,
                "wsSettings": ws,
            })
        }
        _ => return Err("This VLESS transport or flow is not supported."),
    }};

    let mut rules = Vec::new();
    if !direct_domains.is_empty() {
        let exceptions = direct_domains.iter().map(|name| normalize_suffix(name).map(|name| domain_match(&name))).collect::<Result<Vec<_>, _>>()?;
        rules.push(json!({ "type":"field", "domain":exceptions, "outboundTag":DIRECT }));
    }
    if mode != RouteMode::AllTunnel {
        let domestic = [domain_match("ru"), domain_match("xn--p1ai")];
        rules.push(json!({
            "type": "field", "domain": domestic,
            "outboundTag": if mode == RouteMode::DomesticDirect { DIRECT } else { TUNNEL },
        }));
    }
    rules.push(json!({
        "type":"field", "network":"tcp,udp",
        "outboundTag": if mode == RouteMode::DomesticTunnel { DIRECT } else { TUNNEL },
    }));

    let mut outbounds = vec![json!({
        "tag":TUNNEL,
        "protocol":"vless",
        // The current Xray schema uses flat settings (the legacy vnext form was removed).
        // 'none' is the inner VLESS setting, not a TLS downgrade.
        "settings":{
            "address":endpoint.host,
            "port":endpoint.port,
            "id":endpoint.id,
            "encryption":"none",
            "flow":flow,
        },
        "streamSettings":stream,
    })];
    if mode != RouteMode::AllTunnel || !direct_domains.is_empty() {
        outbounds.push(json!({"tag":DIRECT,"protocol":"freedom","settings":{}}));
    }

    Ok(json!({
        "log":{"access":"none","error":"none","loglevel":"none"},
        "inbounds":[{
            "tag":HTTP_IN,
            "listen":"127.0.0.1",
            "port":port,
            "protocol":"http",
            "settings":{"allowTransparent":false},
        }],
        // The HTTP proxy knows the request hostname. Do not sniff, rewrite, or pre-resolve it
        // for classification. The first outbound is also the tunnel if no field were matched.
        "outbounds":outbounds,
        "routing":{"domainStrategy":"AsIs","rules":rules},
    }))
}

/// Guard for a user-selected, explicitly trusted local Xray executable.
/// The config is not written to disk or placed on the command line.
pub struct CoreProcess {
    #[cfg(windows)]
    child: std::process::Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(windows)]
    port: u16,
}

impl CoreProcess {
    pub fn start(exe: &Path, config: Value, port: u16) -> Result<Self, &'static str> {
        #[cfg(windows)]
        {
            windows_launch::start(exe, config, port)
        }
        #[cfg(not(windows))]
        {
            let _ = (exe, config, port);
            Err("The Vertune Xray integration is available only on Windows.")
        }
    }

    /// This confirms the local listener, not an end-to-end remote connection.
    pub fn is_running(&mut self) -> bool {
        #[cfg(windows)]
        {
            matches!(self.child.try_wait(), Ok(None))
                && matches!(
                    windows_launch::listener_owner(self.port),
                    Ok(Some(pid)) if pid == self.child.id()
                )
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

#[cfg(windows)]
impl Drop for CoreProcess {
    fn drop(&mut self) {
        // This is the last handle to our job; closing it also handles any
        // descendants of this Xray, without touching unrelated processes.
        if let Some(job) = self.job.take() {
            drop(job);
            let _ = self.child.wait();
        } else if !matches!(self.child.try_wait(), Ok(Some(_))) {
            // Covers a startup error before assignment, when no configuration
            // has been sent to the process.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(windows)]
mod windows_launch {
    use super::{CoreProcess, Value, HTTP_IN};
    use std::ffi::c_void;
    use std::io::Write;
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::process::{Command, Stdio};
    use std::sync::mpsc::{self, TryRecvError};
    use std::thread;
    use std::time::{Duration, Instant};

    const INVALID_EXE: &str = "Choose a trusted, locally installed xray.exe.";
    const TABLE_ERROR: &str = "Could not verify the local proxy listener on Windows.";
    const START_ERROR: &str = "Xray rejected the proxy configuration or could not start.";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const AF_INET: u32 = 2;
    const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    const JOB_ERROR: &str = "Could not safely bind Xray to the Vertune process.";

    fn cleanup_job() -> Result<OwnedHandle, &'static str> {
        // Unnamed and non-inheritable; neither Xray nor a different browser
        // process can keep the cleanup handle alive by inheriting it.
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(|_| JOB_ERROR)?;
        // SAFETY: CreateJobObjectW returned a new owned handle.
        let job = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the matching structure is initialized and lives through the call.
        unsafe {
            SetInformationJobObject(
                handle, JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        }.map_err(|_| JOB_ERROR)?;
        Ok(job)
    }

    fn attach_cleanup_job(job: &OwnedHandle, child: &std::process::Child) -> Result<(), &'static str> {
        // SAFETY: these are live borrowed handles for this newly spawned child
        // and its own dedicated job. No process enumeration or name matching.
        unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))
        }.map_err(|_| JOB_ERROR)
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        #[link_name = "GetExtendedTcpTable"]
        fn get_extended_tcp_table(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            family: u32,
            class: u32,
            reserved: u32,
        ) -> u32;
    }

    // TCP table rows consist of six native DWORDs. Windows stores the address and
    // lower 16 bits of the port in network order. A u32 buffer supplies correct alignment.
    pub(super) fn listener_owner(port: u16) -> Result<Option<u32>, &'static str> {
        let mut bytes = 4096u32;
        for _ in 0..5 {
            if bytes > 4 * 1024 * 1024 {
                return Err(TABLE_ERROR);
            }
            let mut table = vec![0u32; (bytes as usize + 3) / 4];
            // SAFETY: table is writable/aligned for the given byte size and size points to a DWORD.
            let result = unsafe {
                get_extended_tcp_table(
                    table.as_mut_ptr().cast(), &mut bytes, 0, AF_INET,
                    TCP_TABLE_OWNER_PID_LISTENER, 0,
                )
            };
            if result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if result != 0 {
                return Err(TABLE_ERROR);
            }
            let row_count = table[0] as usize;
            if row_count > (table.len() - 1) / 6 {
                return Err(TABLE_ERROR);
            }
            let mut owner = None;
            for row in table[1..1 + row_count * 6].chunks_exact(6) {
                if u16::from_be(row[2] as u16) != port {
                    continue;
                }
                // Refuse ambiguous, wildcard, or externally accessible listeners.
                if row[1].to_ne_bytes() != Ipv4Addr::LOCALHOST.octets() || owner.is_some() {
                    return Err(TABLE_ERROR);
                }
                owner = Some(row[5]);
            }
            return Ok(owner);
        }
        Err(TABLE_ERROR)
    }

    fn local_path(exe: &Path) -> bool {
        exe.is_absolute()
            && matches!(exe.components().next(),
                Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            )
    }

    fn trusted_local_path(exe: &Path) -> Result<PathBuf, &'static str> {
        if !local_path(exe) {
            return Err(INVALID_EXE);
        }
        let exe = exe.canonicalize().map_err(|_| INVALID_EXE)?;
        if !local_path(&exe)
            || !exe.is_file()
            || !exe.file_name().and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("xray.exe"))
        {
            return Err(INVALID_EXE);
        }
        Ok(exe)
    }

    pub(super) fn start(exe: &Path, config: Value, port: u16) -> Result<CoreProcess, &'static str> {
        let inbound = config["inbounds"].as_array().ok_or(START_ERROR)?;
        if port < 1024
            || inbound.len() != 1
            || inbound[0]["listen"] != "127.0.0.1"
            || inbound[0]["port"].as_u64() != Some(u64::from(port))
            || inbound[0]["protocol"] != "http"
            || inbound[0]["tag"] != HTTP_IN
        {
            return Err(START_ERROR);
        }
        let exe = trusted_local_path(exe)?;
        if listener_owner(port)?.is_some() {
            return Err("The local proxy port is in use. Try starting the proxy again.");
        }
        let bytes = serde_json::to_vec(&config).map_err(|_| START_ERROR)?;
        drop(config);
        if bytes.len() > 16 * 1024 {
            return Err("The proxy configuration is too large.");
        }
        let mut cmd = Command::new(&exe);
        let workdir = exe.parent().ok_or(INVALID_EXE)?;
        cmd.args(["run", "-config", "stdin:", "-format", "json"])
            .current_dir(workdir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        // Keep Windows OS lookup variables but drop Xray config/asset and logging overrides.
        for key in ["SystemRoot", "WINDIR"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let job = cleanup_job()?;
        let child = cmd.spawn().map_err(|_| START_ERROR)?;
        let mut process = CoreProcess { child, port, job: None };
        attach_cleanup_job(&job, &process.child)?;
        process.job = Some(job);
        let mut stdin = process.child.stdin.take().ok_or(START_ERROR)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        // Give the overall startup a deadline even if the child never reads stdin.
        thread::Builder::new()
            .name("vertune-xray-config".into())
            .spawn(move || {
                let sent = stdin.write_all(&bytes).is_ok();
                drop(stdin); // Xray's stdin config reader waits for EOF.
                let _ = sender.send(sent);
            })
            .map_err(|_| START_ERROR)?;

        let deadline = Instant::now() + Duration::from_secs(5);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut config_sent = false;
        while Instant::now() < deadline {
            if !config_sent {
                match receiver.try_recv() {
                    Ok(true) => config_sent = true,
                    Ok(false) | Err(TryRecvError::Disconnected) => return Err(START_ERROR),
                    Err(TryRecvError::Empty) => (),
                }
            }
            if !matches!(process.child.try_wait(), Ok(None)) {
                return Err(START_ERROR);
            }
            if let Some(pid) = listener_owner(port)? {
                if pid != process.child.id() {
                    return Err("The local proxy port belongs to another process.");
                }
                if config_sent && TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok()
                    && process.is_running()
                {
                    return Ok(process);
                }
            }
            thread::sleep(Duration::from_millis(35));
        }
        Err("Xray did not open a verified local proxy listener in time.")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const CHILD_FLAG: &str = "VERTUNE_TEST_JOB_WAIT";

        #[test]
        fn owned_child_fixture() {
            if std::env::var_os(CHILD_FLAG).is_some() {
                thread::sleep(Duration::from_secs(30));
            }
        }

        #[test]
        fn cleanup_job_ends_only_its_child() {
            fn fixture() -> CoreProcess {
                let child = Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "vless_core::windows_launch::tests::owned_child_fixture"])
                    .env(CHILD_FLAG, "1")
                    .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn().unwrap();
                CoreProcess { child, port: 0, job: None }
            }
            let mut owned = fixture();
            let mut unrelated = fixture();
            let job = cleanup_job().unwrap();
            attach_cleanup_job(&job, &owned.child).unwrap();
            assert!(owned.child.try_wait().unwrap().is_none());
            drop(job);
            let deadline = Instant::now() + Duration::from_secs(3);
            while owned.child.try_wait().unwrap().is_none() {
                assert!(Instant::now() < deadline, "closing the job must end its child");
                thread::sleep(Duration::from_millis(20));
            }
            assert!(unrelated.child.try_wait().unwrap().is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_endpoint() -> Endpoint {
        Endpoint {
            id: "00000000-0000-4000-8000-000000000001".into(),
            host: "example.com".into(),
            port: 443,
            label: "Sample".into(),
            transport: "tcp".into(),
            security: "tls".into(),
            server_name: None,
            flow: None,
            path: None,
            host_header: None,
            reality: None,
        }
    }

    #[test]
    fn restricts_http_listener_and_fails_closed_for_all_tunnel() {
        let cfg = make_config(&test_endpoint(), 49152, RouteMode::AllTunnel, &[]).unwrap();
        assert_eq!(cfg["inbounds"][0]["listen"], "127.0.0.1");
        assert_eq!(cfg["inbounds"][0]["port"], 49152);
        assert_eq!(cfg["inbounds"][0]["protocol"], "http");
        assert_eq!(cfg["inbounds"][0]["settings"]["allowTransparent"], false);
        assert_eq!(cfg["outbounds"].as_array().unwrap().len(), 1);
        assert_eq!(cfg["outbounds"][0]["tag"], TUNNEL);
        assert_eq!(cfg["routing"]["rules"][0]["outboundTag"], TUNNEL);
        assert_eq!(cfg["routing"]["domainStrategy"], "AsIs");
        assert!(cfg["outbounds"][0]["settings"].get("vnext").is_none());
        assert_eq!(cfg["outbounds"][0]["settings"]["encryption"], "none");
    }

    #[test]
    fn prioritizes_explicit_exceptions_and_sets_suffix_boundaries() {
        let exception = "*.Пример.РФ.".to_string();
        let routes = make_config(&test_endpoint(), 49152, RouteMode::DomesticTunnel, &[exception]).unwrap();
        let rules = routes["routing"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["outboundTag"], DIRECT);
        assert_eq!(rules[0]["domain"][0], "regexp:(?i)(^|[.])xn--e1afmkfd[.]xn--p1ai[.]?$");
        assert_eq!(rules[1]["domain"][0], "regexp:(?i)(^|[.])ru[.]?$");
        assert_eq!(rules[1]["outboundTag"], TUNNEL);
        assert_eq!(rules[2]["outboundTag"], DIRECT);

        let routes = make_config(&test_endpoint(), 49152, RouteMode::DomesticDirect, &[]).unwrap();
        assert_eq!(routes["routing"]["rules"][0]["outboundTag"], DIRECT);
        assert_eq!(routes["routing"]["rules"][1]["outboundTag"], TUNNEL);
        assert!(make_config(&test_endpoint(), 49152, RouteMode::AllTunnel, &["https://a.com".into()]).is_err());
    }

    #[test]
    fn websocket_requires_tls_and_disallows_vision() {
        let mut endpoint = test_endpoint();
        endpoint.transport = "ws".into();
        endpoint.path = Some("/test".into());
        endpoint.host_header = Some("example.net".into());
        let cfg = make_config(&endpoint, 49152, RouteMode::AllTunnel, &[]).unwrap();
        let stream = &cfg["outbounds"][0]["streamSettings"];
        assert_eq!(stream["wsSettings"]["path"], "/test");
        assert_eq!(stream["wsSettings"]["host"], "example.net");
        assert_eq!(stream["tlsSettings"]["alpn"][0], "http/1.1");
        assert!(stream["tlsSettings"].get("allowInsecure").is_none());

        endpoint.flow = Some("xtls-rprx-vision".into());
        assert!(make_config(&endpoint, 49152, RouteMode::AllTunnel, &[]).is_err());
        endpoint.flow = None;
        endpoint.security = "none".into();
        assert!(make_config(&endpoint, 49152, RouteMode::AllTunnel, &[]).is_err());
    }
}
