use crate::transfer::{run, Job};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicUsize, Ordering::*},
        Arc,
    },
    thread,
    time::Duration,
};
#[test]
fn local_transfers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let bytes: Arc<Vec<u8>> = Arc::new((0..1_350_017).map(|i| (i % 251) as u8).collect());
    let source = bytes.clone();
    let count = Arc::new(AtomicUsize::new(0));
    let workers = count.clone();
    thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let data = source.clone();
            let counter = workers.clone();
            thread::spawn(move || {
                let mut conn = conn;
                let mut request = [0; 4096];
                let n = conn.read(&mut request).unwrap_or_default();
                let req = String::from_utf8_lossy(&request[..n]).to_ascii_lowercase();
                let range = req
                    .lines()
                    .find_map(|s| s.strip_prefix("range: bytes="))
                    .and_then(|r| r.split_once('-'));
                let mut status = "200 OK";
                let mut extra = String::new();
                let mut payload = &data[..];
                if let Some((a, b)) = range.filter(|_| !req.contains("/plain")) {
                    let (start, end) = (
                        a.parse::<usize>().unwrap(),
                        b.parse::<usize>().unwrap_or(data.len() - 1),
                    );
                    payload = &data[start..=end];
                    status = "206 Partial Content";
                    let mut tag = "v1";
                    if end != 0 && !req.contains("/resume") {
                        if req.contains("/bad") {
                            tag = "v2"
                        } else {
                            counter.fetch_add(1, SeqCst);
                            for _ in 0..100 {
                                if counter.load(SeqCst) == 4 {
                                    break;
                                }
                                thread::sleep(Duration::from_millis(5))
                            }
                        }
                    }
                    extra = format!(
                        "Content-Range: bytes {start}-{end}/{}\r\nETag: \"{tag}\"\r\n",
                        data.len()
                    );
                }
                let _ = write!(
                    conn,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
                    payload.len()
                );
                let _ = conn.write_all(payload);
            });
        }
    });
    let folder = std::env::temp_dir().join(format!("vertune-job-{}", std::process::id()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        for (id, file, lanes) in [(1, "good", 4), (2, "plain", 1), (3, "bad", 1)] {
            let job = Arc::new(Job::default());
            let path = run(format!("{base}/{file}"), folder.clone(), id, job.clone())
                .await
                .unwrap();
            assert_eq!(job.lanes.load(Relaxed), lanes);
            assert!(std::fs::read(path).unwrap() == *bytes);
        }
        assert_eq!(count.load(SeqCst), 4);
        // Exercise the same entry point as regular, profile-backed UI jobs.
        count.store(0, SeqCst);
        for (i, file, lanes) in [(31, "good", 4), (32, "plain", 1), (33, "bad", 1)] {
            let job = Arc::new(Job::default());
            let output = crate::transfer::run_saved(format!("{base}/{file}"), folder.clone(), i,
                job.clone(), Some(i)).await.unwrap();
            assert!(std::fs::read(&output).unwrap() == *bytes);
            assert_eq!(job.lanes.load(Relaxed), lanes);
            std::fs::remove_file(output).unwrap();
        }
        // The server gates each successful request on all four arriving.
        assert_eq!(count.load(SeqCst), 4);
        let tmp = folder.join(".luma-resume-91.part");
        std::fs::write(&tmp, &bytes[..55000]).unwrap();
        std::fs::write(tmp.with_extension("etag"), r#""v1""#).unwrap();
        let output = crate::transfer::run_saved(
            format!("{base}/resume"),
            folder.clone(),
            6,
            Arc::new(Job::default()),
            Some(91),
        )
        .await
        .unwrap();
        assert!(std::fs::read(&output).unwrap() == *bytes);
        std::fs::remove_file(output).unwrap();
        let job = Arc::new(Job::default());
        job.control.store(1, Relaxed);
        let task = tokio::spawn(run(format!("{base}/plain"), folder.clone(), 4, job.clone()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(job.bytes.load(Relaxed), 0);
        assert!(!task.is_finished());
        job.control.store(0, Relaxed);
        assert!(std::fs::read(task.await.unwrap().unwrap()).unwrap() == *bytes);
        let job = Arc::new(Job::default());
        job.control.store(2, Relaxed);
        assert!(run(format!("{base}/plain"), folder.clone(), 5, job)
            .await
            .is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
    });
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn saved_download_survives_interrupted_parallel_batch_and_changed_file() {
    use crate::transfer::run_saved;
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::AtomicBool;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/file", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let alive = Arc::new(AtomicBool::new(true));
    let interrupted = Arc::new(AtomicBool::new(true));
    let changed = Arc::new(AtomicBool::new(false));
    let first_bytes = Arc::new(AtomicUsize::new(usize::MAX));
    let size = 5 * 1024 * 1024 + 19;
    let data: Arc<Vec<u8>> = Arc::new((0..size).map(|i| (i % 251) as u8).collect());
    let (active, fail, version, minimum, content) =
        (alive.clone(), interrupted.clone(), changed.clone(), first_bytes.clone(), data.clone());
    let server = thread::spawn(move || {
        while active.load(SeqCst) {
            let Ok((mut conn, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            let (fail, version, minimum, content) =
                (fail.clone(), version.clone(), minimum.clone(), content.clone());
            thread::spawn(move || {
                let mut head = BufReader::new(&conn);
                let mut range = String::new();
                loop {
                    let mut line = String::new();
                    if head.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = value.trim().to_owned();
                    }
                }
                drop(head);
                let (a,b) = range.split_once('-').unwrap();
                let (a,b): (usize,usize) = (a.parse().unwrap(), b.parse().unwrap());
                let tag = if version.load(SeqCst) { "v2" } else { "v1" };
                let bytes = &content[a..=b];
                if b != 0 { minimum.fetch_min(a, SeqCst); }
                let _ = write!(conn, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r\nETag: \"{tag}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", content.len(), bytes.len());
                if a >= 4 * 1024 * 1024 && fail.load(SeqCst) {
                    let _ = conn.write_all(&bytes[..1]);
                } else {
                    let _ = conn.write_all(bytes);
                }
            });
        }
    });
    let folder = std::env::temp_dir().join(format!("vertune-ordered-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let partial = folder.join(".luma-resume-9234.part");
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    rt.block_on(async {
        let start = Arc::new(Job::default());
        assert!(run_saved(base.clone(), folder.clone(), 1, start.clone(), Some(9234)).await.is_err());
        let checkpoint = std::fs::read(&partial).unwrap();
        assert_eq!(checkpoint.len(), 4 * 1024 * 1024);
        assert_eq!(checkpoint.as_slice(), &data[..checkpoint.len()]);
        assert_eq!(start.bytes.load(Relaxed), checkpoint.len() as u64);
        assert!(!folder.join("Vertune-file").exists());
        interrupted.store(false, SeqCst);
        first_bytes.store(usize::MAX, SeqCst);
        let resume = Arc::new(Job::default());
        let out = run_saved(base.clone(), folder.clone(), 2, resume.clone(), Some(9234)).await.unwrap();
        assert_eq!(first_bytes.load(SeqCst), checkpoint.len());
        assert_eq!(resume.lanes.load(Relaxed), 4);
        assert_eq!(resume.bytes.load(Relaxed), size as u64);
        assert_eq!(std::fs::read(&out).unwrap().as_slice(), data.as_slice());
        assert!(!partial.exists() && !partial.with_extension("etag").exists());
        // A changed strong validator invalidates the entire saved prefix.
        std::fs::write(&partial, vec![42; 80_000]).unwrap();
        std::fs::write(partial.with_extension("etag"), "\"v1\"").unwrap();
        changed.store(true, SeqCst);
        first_bytes.store(usize::MAX, SeqCst);
        let out = run_saved(base.clone(), folder.clone(), 3, Arc::new(Job::default()), Some(9234)).await.unwrap();
        assert_eq!(first_bytes.load(SeqCst), 0);
        assert_eq!(std::fs::read(&out).unwrap().as_slice(), data.as_slice());
    });
    alive.store(false, SeqCst);
    server.join().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn saved_transfer_rejects_duplicate_writer() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let folder = std::env::temp_dir().join(format!("vertune-exclusive-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    rt.block_on(async {
        let job = Arc::new(Job::default()); job.control.store(1, SeqCst);
        let work = tokio::spawn(crate::transfer::run_saved("http://127.0.0.1:9/file".into(), folder.clone(), 1, job.clone(), Some(4)));
        for _ in 0..100 { if folder.join(".luma-resume-4.part").exists() {break} tokio::time::sleep(Duration::from_millis(5)).await; }
        let second = crate::transfer::run_saved("http://127.0.0.1:9/file".into(), folder.clone(), 2, Arc::new(Job::default()), Some(4)).await.unwrap_err();
        assert!(second.contains("занять файл загрузки"), "{second}");
        job.control.store(2, SeqCst);
        assert!(work.await.unwrap().is_err());
    });
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn saved_download_falls_back_when_server_rejects_range() {
    use std::io::{BufRead, BufReader};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut received = Vec::new();
        for conn in listener.incoming().take(3) {
            let mut socket = conn.unwrap();
            let mut reader = BufReader::new(&socket);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut range = false;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
                range |= line.to_ascii_lowercase().starts_with("range:");
            }
            drop(reader);
            let protected = request.starts_with("GET /protected ");
            received.push((protected, range));
            let response = if protected {
                &b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"[..]
            } else if range {
                &b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"[..]
            } else {
                &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"[..]
            };
            socket.write_all(response).unwrap();
        }
        received
    });
    let folder = std::env::temp_dir().join(format!("vertune-range-400-{}-{}", std::process::id(), addr.port()));
    std::fs::create_dir(&folder).unwrap();
    let occupied = folder.join("Vertune-file.txt");
    let partial = folder.join(".luma-resume-71.part");
    let protected_partial = folder.join(".luma-resume-72.part");
    std::fs::write(&occupied, b"keep me").unwrap();
    std::fs::write(&partial, b"stale prefix").unwrap();
    std::fs::write(&protected_partial, b"stay resumable").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    rt.block_on(async {
        let run = crate::transfer::run_saved;
        let output = run(format!("http://{addr}/file.txt"), folder.clone(), 1, Arc::new(Job::default()), Some(71)).await.unwrap();
        assert_eq!(output, folder.join("1-Vertune-file.txt"));
        assert_eq!(std::fs::read(output).unwrap(), b"hello");
        assert_eq!(std::fs::read(&occupied).unwrap(), b"keep me");
        assert!(!partial.exists());
        let denied = run(format!("http://{addr}/protected"), folder.clone(), 2, Arc::new(Job::default()), Some(72)).await.unwrap_err();
        assert_eq!(denied, "HTTP 401");
        assert_eq!(std::fs::read(&protected_partial).unwrap(), b"stay resumable");
    });
    assert_eq!(server.join().unwrap(), vec![(false,true), (false,false), (true,true)]);
    std::fs::remove_dir_all(folder).unwrap();
}
