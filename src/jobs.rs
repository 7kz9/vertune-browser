use vertune::transfer::{self, Job};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, Arc},
};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
pub fn folder() -> PathBuf {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None)
            .map(|p| PathBuf::from(webview2_com::take_pwstr(p)))
            .unwrap_or_else(|_| vertune::profile::directory().join("Downloads"))
    }
}
pub struct Direct {
    job: Arc<Job>,
    info: Value,
}
impl Direct {
    pub fn start(
        url: String,
        id: u64,
        rt: &tokio::runtime::Runtime,
        proxy: crate::Proxy,
        key: Option<u64>,
        proxy_port: Option<u16>,
    ) -> Self {
        let job = Arc::new(Job::default());
        let j = job.clone();
        let dir = folder();
        let info = json!({"id":format!("d{id}"),"path":transfer::name(&url),"status":"active"});
        rt.spawn(async move {
            let data = match transfer::run_saved_with_proxy(url, dir, id, j.clone(), key, proxy_port).await {
                Ok(path) => json!({"status":"complete","path":path}),
                Err(message) => json!({"status":"stopped","message":message}),
            };
            let _ = proxy.send_event(json!([
                "directResult",
                id,
                data,
                if j.control.load(Relaxed) == 2 || data["status"] == "complete" {
                    key
                } else {
                    None
                },
                key
            ]));
        });
        Self { job, info }
    }
    pub fn control(&self, action: &str) {
        if self.job.control.load(Relaxed) != 2 {
            self.job.control.store(
                match action {
                    "pause" => 1,
                    "resume" => 0,
                    "cancel" => 2,
                    _ => return,
                },
                Relaxed,
            )
        }
    }
    pub fn finish(&mut self, details: &Value) {
        for (k, v) in details.as_object().unwrap() {
            self.info[k] = v.clone()
        }
    }
    pub fn info(&self) -> Value {
        let mut v = self.info.clone();
        v["bytes"] = self.job.bytes.load(Relaxed).into();
        v["total"] = self.job.total.load(Relaxed).into();
        v["lanes"] = self.job.lanes.load(Relaxed).into();
        if v["status"] == "active" && self.job.control.load(Relaxed) == 1 {
            v["status"] = "paused".into()
        }
        v
    }
}
