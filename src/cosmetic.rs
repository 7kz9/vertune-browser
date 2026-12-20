//! Small first-party, exact-host cosmetic rules, separate from network filtering.
//! Selectors are data for querySelectorAll, never interpolated into CSS or JS.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const MAX_FILE: usize = 512 * 1024;
const MAX_RULES: usize = 512;
const MAX_HOST_RULES: usize = 64;
const MAX_SELECTOR: usize = 512;
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// Exact normalized DNS/punycode or IPv4 host; no URL, port, or wildcard.
pub fn normalize_host(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    if lower.split('.').any(|label| {
        label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }) {
        return None;
    }
    // Require canonical IPv4 when the input consists entirely of numeric labels.
    if lower.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && lower.parse::<std::net::Ipv4Addr>().is_err()
    {
        return None;
    }
    Some(lower)
}

fn ident(s: &str) -> usize {
    let mut b = s.bytes();
    match b.next() {
        Some(c) if c.is_ascii_alphabetic() || c == b'_' => {}
        Some(b'-') if b.next().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_' || c == b'-') => {}
        _ => return 0,
    }
    usize::from(s.starts_with('-')) + 1
        + b.take_while(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_').count()
}
fn compound(mut s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let tag = ident(s);
    s = &s[tag..];
    let mut terms = usize::from(tag != 0);
    let mut ids = 0;
    while let Some(tail) = s.strip_prefix('#').or_else(|| s.strip_prefix('.')) {
        if s.starts_with('#') {
            ids += 1;
        }
        let len = ident(tail);
        if len == 0 || ids > 1 || terms >= 8 {
            return false;
        }
        terms += 1;
        s = &tail[len..];
    }
    if terms == 0 {
        return false;
    }
    if s.is_empty() {
        return true;
    }
    tag > 0 && s.strip_prefix(":nth-of-type(")
        .and_then(|n| n.strip_suffix(')'))
        .is_some_and(|n| !n.starts_with('0') && n.bytes().all(|c| c.is_ascii_digit())
            && n.parse::<u32>().is_ok_and(|n| (1..=100_000).contains(&n)))
}

/// Deliberately supports only the small ASCII subset emitted by the picker:
/// a tag, id, classes, optional numeric nth-of-type, and exact child ancestry.
pub fn validate_selector(selector: &str) -> bool {
    !selector.is_empty() && selector.len() <= MAX_SELECTOR && selector.is_ascii()
        && selector.split(" > ").count() <= 16
        && selector.split(" > ").all(compound)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    host: String,
    selector: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    version: u8,
    rules: Vec<Row>,
}
type Index = BTreeMap<String, Vec<String>>;

pub struct Rules {
    path: Option<PathBuf>,
    index: Index,
}
fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
fn load(path: &Path) -> io::Result<Index> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Index::new()),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE { return Err(invalid("Cosmetic rules file too large")); }
    let disk: Disk = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if disk.version != 1 || disk.rules.len() > MAX_RULES {
        return Err(invalid("Unsupported cosmetic rules version or capacity"));
    }
    let mut index = Index::new();
    for row in disk.rules {
        let host = normalize_host(&row.host).ok_or_else(|| invalid("Invalid cosmetic host"))?;
        if !validate_selector(&row.selector) { return Err(invalid("Invalid cosmetic selector")); }
        let list = index.entry(host).or_default();
        if !list.contains(&row.selector) {
            if list.len() >= MAX_HOST_RULES { return Err(invalid("Too many cosmetic rules for host")); }
            list.push(row.selector);
        }
    }
    Ok(index)
}
fn save(path: &Path, index: &Index) -> io::Result<()> {
    let disk = Disk {
        version: 1,
        rules: index.iter().flat_map(|(host, list)| list.iter().map(|selector| Row {
            host: host.clone(),
            selector: selector.clone(),
        })).collect(),
    };
    let bytes = serde_json::to_vec(&disk).map_err(io::Error::other)?;
    if bytes.len() > MAX_FILE { return Err(invalid("Cosmetic rules file too large")); }
    let mut name = path.file_name().ok_or_else(|| invalid("Invalid cosmetic rules path"))?.to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), TEMP_ID.fetch_add(1, Ordering::Relaxed)));
    let stage = path.with_file_name(name);
    let mut file = OpenOptions::new().create_new(true).write(true).open(&stage)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&stage, path)
    })();
    if result.is_err() { let _ = fs::remove_file(stage); }
    result
}

impl Rules {
    /// Only call in normal/persistent sessions. Private and safe modes use
    /// memory(), with their own empty state, or disable this feature entirely.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        Ok(Self { index: load(&path)?, path: Some(path) })
    }

    pub fn memory() -> Self {
        Self { path: None, index: Index::new() }
    }

    pub fn selectors(&self, host: &str) -> Vec<String> {
        normalize_host(host)
            .and_then(|host| self.index.get(&host).cloned())
            .unwrap_or_default()
    }

    pub fn add(&mut self, host: &str, selector: &str) -> io::Result<bool> {
        self.change(host, selector, true)
    }

    pub fn remove(&mut self, host: &str, selector: &str) -> io::Result<bool> {
        self.change(host, selector, false)
    }

    fn change(&mut self, host: &str, selector: &str, add: bool) -> io::Result<bool> {
        let host = normalize_host(host).ok_or_else(|| invalid("Invalid cosmetic host"))?;
        if !validate_selector(selector) { return Err(invalid("Invalid cosmetic selector")); }
        let _lock = if let Some(path) = &self.path {
            if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            let mut filename = path.file_name().ok_or_else(|| invalid("Invalid cosmetic rules path"))?.to_os_string();
            filename.push(".lock");
            let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
                .open(path.with_file_name(filename))?;
            file.try_lock().map_err(io::Error::other)?;
            Some(file)
        } else { None };
        // Refresh under the lock so independent windows cannot erase each
        // other's updates. An unsuccessful edit leaves in-memory state intact.
        let mut next = match &self.path {
            Some(path) => load(path)?,
            None => self.index.clone(),
        };
        let present = next.get(&host).is_some_and(|rules| rules.iter().any(|r| r == selector));
        let changed = add != present;
        if changed {
            if add {
                if next.values().map(Vec::len).sum::<usize>() >= MAX_RULES {
                    return Err(invalid("Too many cosmetic rules"));
                }
                let list = next.entry(host).or_default();
                if list.len() >= MAX_HOST_RULES {
                    return Err(invalid("Too many cosmetic rules for host"));
                }
                list.push(selector.to_owned());
            } else if let Some(list) = next.get_mut(&host) {
                list.retain(|rule| rule != selector);
                if list.is_empty() { next.remove(&host); }
            }
            if let Some(path) = &self.path { save(path, &next)?; }
        }
        self.index = next;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_hosts_and_selector_subset() {
        assert_eq!(normalize_host("EXample.COM."), Some("example.com".into()));
        assert_eq!(normalize_host("127.0.0.1"), Some("127.0.0.1".into()));
        for bad in ["https://example.com", "*.example.com", "x:80", "x/y", "x..", "x_1", "123", " X", "é.com"] {
            assert_eq!(normalize_host(bad), None, "{bad}");
        }
        for good in ["#ad", ".banner", "section.notice > div.hidden:nth-of-type(12)", "section > span._d"] {
            assert!(validate_selector(good), "{good}");
        }
        for bad in ["", "#a, #b", "div[title]", "div/**/ > p", "#a\n", "a:has(*)", "div > *",
            "div:nth-of-type(-1)", "div:nth-of-type(01)", "#a{color:red}", "a#bad#other", "#1", "#a\\20",
            "div\u{85}> p", "a > ", "#a  > p", "a + b", "/html/body"] {
            assert!(!validate_selector(bad), "{bad:?}");
        }
    }
    #[test]
    fn bounded_and_memory_only() {
        let mut local = Rules::memory();
        for n in 0..MAX_HOST_RULES {
            assert!(local.add("example.test", &format!("#rule{n}")).unwrap());
        }
        assert!(local.add("example.test", "#overflow").is_err());
        assert_eq!(local.selectors("www.example.test").len(), 0);
        assert!(Rules::memory().selectors("example.test").is_empty());
    }
    #[test]
    fn save_reopen_dedupe_remove_and_bad_file_are_transactional() {
        let dir = std::env::temp_dir().join(format!("vertune-cosmetic-{}-{}", std::process::id(), TEMP_ID.fetch_add(1, Ordering::Relaxed)));
        let path = dir.join("cosmetic.json");
        let mut a = Rules::open(path.clone()).unwrap();
        let mut b = Rules::open(path.clone()).unwrap();
        assert!(a.add("EXAMPLE.test.", "#a").unwrap());
        assert!(b.add("example.test", "main > .b").unwrap());
        assert!(!b.add("example.test", "#a").unwrap());
        let mut c = Rules::open(path.clone()).unwrap();
        assert_eq!(c.selectors("example.test"), ["#a", "main > .b"]);
        assert!(c.remove("example.test", "#a").unwrap());
        assert!(!c.remove("example.test", "#a").unwrap());
        assert_eq!(Rules::open(path.clone()).unwrap().selectors("example.test"), ["main > .b"]);
        fs::write(&path, "broken").unwrap();
        assert!(c.add("example.test", ".c").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken");
        assert_eq!(c.selectors("example.test"), ["main > .b"]);
        assert!(Rules::open(path.clone()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
