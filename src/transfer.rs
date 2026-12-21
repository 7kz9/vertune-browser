// Direct URLs only. This client never imports browser cookies or credentials.
use reqwest::{header::*, Client, Response};
use std::{
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering::*},
        Arc,
    },
    time::Duration,
};
use url::Url;
#[derive(Default)]
pub struct Job {
    pub control: AtomicU8, // 0 running, 1 paused, 2 cancelled
    pub bytes: AtomicU64,
    pub total: AtomicU64,
    pub lanes: AtomicU8,
}
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
impl Job {
    async fn check(&self) -> Result<()> {
        while self.control.load(Relaxed) == 1 {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if self.control.load(Relaxed) == 2 {
            Err("Отменено".into())
        } else {
            Ok(())
        }
    }
}
fn header(r: &Response, h: HeaderName) -> &str {
    r.headers()
        .get(h)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}
async fn write_range(
    job: Arc<Job>,
    path: PathBuf,
    mut r: Response,
    offset: u64,
    expected: Option<u64>,
) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(err)?;
    f.seek(SeekFrom::Start(offset)).map_err(err)?;
    let mut n = 0;
    loop {
        job.check().await?;
        let Some(chunk) = r.chunk().await.map_err(|_| "Соединение прервано")?
        else {
            break;
        };
        n += chunk.len() as u64;
        if expected.is_some_and(|v| n > v) {
            return Err("Неверная длина".into());
        }
        f.write_all(&chunk).map_err(err)?;
        job.bytes.fetch_add(chunk.len() as u64, Relaxed);
    }
    if expected.is_some_and(|v| v != n) {
        return Err("Файл неполный".into());
    }
    f.flush().map_err(err)
}
pub fn client_with_proxy(port: Option<u16>) -> Result<Client> {
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(5));
    crate::network::with_loopback_proxy(builder, port).build().map_err(err)
}

async fn fetch(c: Client, url: &str, path: &Path, job: Arc<Job>) -> Result<()> {
    let probe = c
        .get(url)
        .header(RANGE, "bytes=0-0")
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|_| "Нет соединения")?;
    if probe.status().as_u16() == 200 {
        let size = probe.content_length();
        job.total.store(size.unwrap_or(0), Relaxed);
        job.lanes.store(1, Relaxed);
        return write_range(job, path.into(), probe, 0, size).await;
    }
    let etag = header(&probe, ETAG).to_owned();
    let size = header(&probe, CONTENT_RANGE)
        .strip_prefix("bytes 0-0/")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let final_url = probe.url().clone();
    let parallel = probe.status().as_u16() == 206
        && size >= 1024 * 1024
        && size <= (1u64 << 50)
        && etag.starts_with('"')
        && etag.ends_with('"')
        && etag.len() >= 2;
    drop(probe);
    if parallel {
        job.total.store(size, Relaxed);
        job.lanes.store(4, Relaxed);
        let mut tasks = tokio::task::JoinSet::new();
        for i in 0..4 {
            let (start, end) = (size * i / 4, size * (i + 1) / 4 - 1);
            let (c, u, j, p, tag) = (
                c.clone(),
                final_url.clone(),
                job.clone(),
                path.to_owned(),
                etag.clone(),
            );
            tasks.spawn(async move {
                let r = c
                    .get(u)
                    .header(IF_RANGE, &tag)
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, format!("bytes={start}-{end}"))
                    .send()
                    .await
                    .map_err(|_| "Сбой сети")?;
                if r.status().as_u16() != 206
                    || header(&r, CONTENT_RANGE) != format!("bytes {start}-{end}/{size}")
                    || header(&r, ETAG) != tag
                {
                    return Err("Диапазон не подтверждён".into());
                }
                write_range(j, p, r, start, Some(end - start + 1)).await
            });
        }
        let mut valid = true;
        while let Some(done) = tasks.join_next().await {
            if !matches!(done, Ok(Ok(()))) {
                valid = false;
                tasks.shutdown().await;
                break;
            }
        }
        if valid {
            return Ok(());
        }
        job.check().await?;
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(path)
            .map_err(err)?;
        job.bytes.store(0, Relaxed);
    }
    job.lanes.store(1, Relaxed);
    let r = c
        .get(url)
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|_| "Не удалось скачать")?;
    if r.status().as_u16() != 200 {
        return Err(format!("HTTP {}", r.status()));
    }
    let size = r.content_length();
    job.total.store(size.unwrap_or(0), Relaxed);
    write_range(job, path.into(), r, 0, size).await
}
pub fn name(url: &str) -> String {
    let raw = Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments()?.next_back().map(String::from))
        .unwrap_or_default();
    let s: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || ".-_".contains(*c))
        .take(105)
        .collect();
    let s = s.trim_matches('.');
    if s.is_empty() {
        "download.bin".into()
    } else {
        format!("Vertune-{s}")
    }
}
pub async fn run(url: String, folder: PathBuf, id: u64, job: Arc<Job>) -> Result<PathBuf> {
    run_saved(url, folder, id, job, None).await
}
// Coordinate jobs with the same persisted key across windows and processes.
// On Windows a separate delete-on-close handle avoids locking the data ranges.
#[cfg(windows)]
fn saved_guard(path: &Path) -> Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(false)
        // Delete the lock on close and do not follow an existing reparse point.
        .share_mode(0).custom_flags(0x04000000 | 0x00200000)
        .open(path.with_extension("lock"))
        .map_err(|e| format!("Не удалось занять файл загрузки: {e}"))
}
#[cfg(not(windows))]
fn saved_guard(path: &Path) -> Result<std::fs::File> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(err)?;
    file.try_lock().map_err(|e| format!("Не удалось занять файл загрузки: {e}"))?;
    Ok(file)
}
pub async fn run_saved(
    url: String,
    folder: PathBuf,
    id: u64,
    job: Arc<Job>,
    key: Option<u64>,
) -> Result<PathBuf> {
    run_saved_with_proxy(url, folder, id, job, key, None).await
}

pub async fn run_saved_with_proxy(
    url: String,
    folder: PathBuf,
    id: u64,
    job: Arc<Job>,
    key: Option<u64>,
    proxy_port: Option<u16>,
) -> Result<PathBuf> {
    if !crate::network::web(&url) {
        return Err("Нужна прямая HTTP(S)-ссылка".into());
    }
    let client = client_with_proxy(proxy_port)?;
    std::fs::create_dir_all(&folder).map_err(err)?;
    let temp = if let Some(k) = key {
        folder.join(format!(".luma-resume-{k}.part"))
    } else {
        folder.join(format!(".vertune-{}-{id}.part", std::process::id()))
    };
    if key.is_none() || !temp.exists() {
        std::fs::File::create_new(&temp).map_err(err)?;
    }
    let _holder = if key.is_some() { Some(saved_guard(&temp)?) } else { None };
    let result = async {
        if key.is_some() {
            resumable(client, &url, &temp, job.clone()).await?
        } else {
            fetch(client, &url, &temp, job.clone()).await?
        }
        job.check().await?;
        #[cfg(windows)]
        {
            let mut zone = temp.as_os_str().to_os_string();
            zone.push(":Zone.Identifier");
            std::fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n").map_err(err)?;
        }
        let base = name(&url);
        for n in 0..999 {
            let out = folder.join(if n == 0 {
                base.clone()
            } else {
                format!("{n}-{base}")
            });
            match std::fs::hard_link(&temp, &out) {
                Ok(()) => return Ok(out),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(err(e)),
            }
        }
        Err("Слишком много копий файла".into())
    }
    .await;
    if key.is_none() || result.is_ok() || job.control.load(Relaxed) == 2 {
        if key.is_some() {
            let _ = std::fs::remove_file(temp.with_extension("etag"));
        }
        let _ = std::fs::remove_file(temp);
    }
    result
}
// Store only the committed, contiguous prefix on disk. A batch uses at most
// four 1 MiB buffers; an interrupted batch can be fetched again after restart.
const BATCH_LANES: u64 = 4;
const LANE_MAX: u64 = 1024 * 1024;
const MAX_RANGE_SIZE: u64 = 1u64 << 50;

fn strong_tag(s: &str) -> bool {
    let v = s.as_bytes();
    v.len() >= 2 && v.first() == Some(&b'"') && v.last() == Some(&b'"')
        && v[1..v.len() - 1].iter().all(|b| *b == b'!' || (0x23..=0x7e).contains(b) || *b >= 0x80)
}
fn identity(r: &Response) -> bool {
    let enc = header(r, CONTENT_ENCODING);
    enc.is_empty() || enc.eq_ignore_ascii_case("identity")
}
fn probe_length(r: &Response) -> Option<u64> {
    if r.status().as_u16() != 206 || !identity(r) { return None; }
    header(r, CONTENT_RANGE).strip_prefix("bytes 0-0/")?.parse::<u64>().ok()
        .filter(|&n| n > 0 && n <= MAX_RANGE_SIZE)
}
fn safe_checkpoint(original: &str, effective: &str) -> bool {
    original == effective && Url::parse(original).is_ok_and(|u|
        u.query().is_none() && u.fragment().is_none() && u.username().is_empty() && u.password().is_none())
}
fn checkpoint_meta(original: &str, effective: &str, tag: &str) -> String {
    if !safe_checkpoint(original, effective) || !strong_tag(tag) { return String::new(); }
    // The profile binds the download key to its URL. This extra lookup key
    // distinguishes reused IDs without putting the URL in the downloads folder.
    // It isn't an integrity digest; a different implementation safely restarts.
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    original.hash(&mut h);
    format!("LUMA1 {:016x}\n{tag}", h.finish())
}
fn same_saved_file(meta: &Path, original: &str, effective: &str, tag: &str) -> bool {
    let expected = checkpoint_meta(original, effective, tag);
    if expected.is_empty() { return false; }
    let Ok(data) = std::fs::read_to_string(meta) else { return false; };
    // Version 0.5.0 stored only the strong validator with the profile job.
    data == expected || data == tag
}
fn start_prefix(path: &Path, meta: &Path, original: &str, effective: &str, tag: &str) -> Result<()> {
    // Never let an old suffix/prefix survive under new metadata.
    let f = std::fs::File::create(path).map_err(err)?;
    f.sync_all().map_err(err)?;
    let mut m = std::fs::File::create(meta).map_err(err)?;
    m.write_all(checkpoint_meta(original, effective, tag).as_bytes()).map_err(err)?;
    m.sync_all().map_err(err)
}
fn batch_ranges(start: u64, size: u64, lanes: u64) -> Vec<(u64, u64)> {
    let count = (size - start).min(LANE_MAX * lanes);
    let per = count.div_ceil(lanes);
    (0..lanes).map(|i| start + per * i).take_while(|&a| a < start + count)
        .map(|a| (a, (a + per).min(start + count) - 1)).collect()
}
async fn one_lane(c: Client, u: Url, tag: String, size: u64, a: u64, b: u64, job: Arc<Job>) -> Result<Option<Vec<u8>>> {
    job.check().await?;
    let mut r = c.get(u.clone()).header(IF_RANGE, &tag).header(ACCEPT_ENCODING, "identity")
        .header(RANGE, format!("bytes={a}-{b}")).send().await.map_err(|_| "Сбой соединения")?;
    if r.status().as_u16() != 206 || r.url() != &u || !identity(&r) || header(&r, ETAG) != tag
        || header(&r, CONTENT_RANGE) != format!("bytes {a}-{b}/{size}") {
        return Ok(None);
    }
    let expected = (b - a + 1) as usize;
    let mut buf = Vec::with_capacity(expected);
    loop {
        job.check().await?;
        let Some(chunk) = r.chunk().await.map_err(|_| "Соединение прервано")? else { break; };
        if chunk.len() > expected - buf.len() { return Err("Неверная длина диапазона".into()); }
        buf.extend_from_slice(&chunk);
    }
    if buf.len() != expected { return Err("Диапазон неполный".into()); }
    Ok(Some(buf))
}
async fn ranged_prefix(c: &Client, url: &Url, tag: &str, size: u64, path: &Path, mut n: u64, job: &Arc<Job>) -> Result<bool> {
    let mut f = std::fs::OpenOptions::new().append(true).open(path).map_err(err)?;
    let lanes = if size - n >= LANE_MAX { BATCH_LANES } else { 1 };
    job.lanes.store(lanes as u8, Relaxed);
    job.total.store(size, Relaxed);
    job.bytes.store(n, Relaxed);
    while n < size {
        job.check().await?;
        let ranges = batch_ranges(n, size, lanes);
        let mut tasks = tokio::task::JoinSet::new();
        let mut batch = vec![None; ranges.len()];
        for (i, (a, b)) in ranges.into_iter().enumerate() {
            let (c, u, t, j) = (c.clone(), url.clone(), tag.to_owned(), job.clone());
            tasks.spawn(async move { one_lane(c,u,t,size,a,b,j).await.map(|p| (i,p)) });
        }
        while let Some(done) = tasks.join_next().await {
            let (i, data) = done.map_err(err)??;
            let Some(data) = data else { tasks.shutdown().await; return Ok(false); };
            batch[i] = Some(data);
        }
        job.check().await?;
        for data in batch {
            let data = data.ok_or("Диапазон отсутствует")?;
            f.write_all(&data).map_err(err)?;
            n += data.len() as u64;
        }
        f.sync_data().map_err(err)?;
        job.bytes.store(n, Relaxed);
    }
    Ok(true)
}
async fn resumable(c: Client, url: &str, path: &Path, job: Arc<Job>) -> Result<()> {
    let meta = path.with_extension("etag");
    job.check().await?;
    let probe = c.get(url).header(RANGE, "bytes=0-0").header(ACCEPT_ENCODING, "identity")
        .send().await.map_err(|_| "Сбой соединения")?;
    let initial = probe.status().as_u16();
    let effective = probe.url().clone();
    let tag = header(&probe, ETAG).to_owned();
    let full = if initial == 200 {
        probe
    } else {
        if let Some(size) = probe_length(&probe).filter(|_| strong_tag(&tag)) {
            drop(probe);
            let mut n = path.metadata().map_err(err)?.len();
            if n > size || !same_saved_file(&meta, url, effective.as_str(), &tag) {
                start_prefix(path, &meta, url, effective.as_str(), &tag)?;
                n = 0;
            }
            if ranged_prefix(&c, &effective, &tag, size, path, n, &job).await? { return Ok(()); }
        } else if !matches!(initial, 206 | 400 | 416) {
            return Err(format!("HTTP {initial}"));
        }
        // Some servers reject the Range probe with 400 but allow a full GET.
        // Keep the checkpoint unless that replacement is a valid 200 response.
        job.check().await?;
        c.get(url).header(ACCEPT_ENCODING, "identity").send().await.map_err(|_| "Сбой соединения")?
    };
    if full.status().as_u16() != 200 || !identity(&full) { return Err(format!("Ответ сервера: HTTP {}", full.status())); }
    start_prefix(path, &meta, url, full.url().as_str(), header(&full, ETAG))?;
    job.lanes.store(1, Relaxed);
    job.bytes.store(0, Relaxed);
    let len = full.content_length();
    job.total.store(len.unwrap_or(0), Relaxed);
    write_range(job, path.into(), full, 0, len).await
}

#[test]
fn checkpoint_metadata_never_stores_urls_or_resumes_signed_or_redirected_requests() {
    let url = "https://example.test/asset.bin";
    let tag = "\"etag\"";
    let meta = checkpoint_meta(url, url, tag);
    assert!(!meta.is_empty() && !meta.contains("example.test") && !meta.contains("asset.bin"));
    assert!(checkpoint_meta(url, "https://cdn.test/asset.bin", tag).is_empty());
    assert!(checkpoint_meta("https://x.test/file?token=redacted", "https://x.test/file?token=redacted", tag).is_empty());
    assert!(checkpoint_meta(url, url, "W/\"weak\"").is_empty());
}

#[test]
fn saved_and_unsaved_downloads_share_the_explicit_proxy_and_fail_closed() {
    use crate::network::proxy_tests::{assert_no_direct_connection, recording_proxy};
    use std::net::TcpListener;

    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = origin.local_addr().unwrap();
    let url = format!("http://{address}/file");
    let (port, requests) = recording_proxy(
        2,
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nproxy",
    );
    let folder = std::env::temp_dir().join(format!("vertune-proxy-test-{}-{port}", std::process::id()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let download = |id, key| {
            run_saved_with_proxy(
                url.clone(),
                folder.clone(),
                id,
                Arc::new(Job::default()),
                key,
                Some(port),
            )
        };
        for (id, key) in [(1, None), (2, Some(2))] {
            let file = download(id, key).await.unwrap();
            assert_eq!(std::fs::read(file).unwrap(), b"proxy");
        }
        let line = format!("GET {url} HTTP/1.1");
        assert_eq!(requests.join().unwrap(), [line.clone(), line]);
        for (id, key) in [(3, None), (4, Some(4))] {
            let result = tokio::time::timeout(Duration::from_secs(5), download(id, key)).await;
            assert!(result.expect("the closed proxy should fail immediately").is_err());
        }
    });
    assert_no_direct_connection(&origin);
    std::fs::remove_dir_all(folder).unwrap();
}
