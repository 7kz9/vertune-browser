use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    time: u64,
    value: String,
    #[serde(default)]
    deleted: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    marks: BTreeMap<String, Entry>,
    prefs: BTreeMap<String, Entry>,
}
impl Snapshot {
    fn clean(&mut self) {
        self.marks.retain(|url, item| {
            url.len() < 8192 && crate::network::web(url) && item.value.len() < 4096
        });
        self.prefs.retain(|k, e| match k.as_str() {
            "bg" => matches!(
                e.value.as_str(),
                "dusk" | "ocean" | "graphite" | "fjord" | "ember" | "silk" | "aurora" | "orbit"
            ),
            "engine" => matches!(e.value.as_str(), "DuckDuckGo" | "Google" | "Яндекс"),
            "block" | "icons" => matches!(e.value.as_str(), "true" | "false"),
            "delay" => matches!(e.value.as_str(), "0" | "5" | "15" | "30" | "60"),
            _ => false,
        });
    }
    fn merge(&mut self, other: Self) {
        for (a, b) in [
            (&mut self.marks, other.marks),
            (&mut self.prefs, other.prefs),
        ] {
            for (key, v) in b {
                if a.get(&key).is_none_or(|x| x < &v) {
                    a.insert(key, v);
                }
            }
        }
    }
}
pub fn sync(dir: &str, local: Value) -> Result<Value, String> {
    let folder = Path::new(dir);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Укажите полный путь к существующей папке".into());
    }
    let file = folder.join("Luma-sync-v1.json");
    let mut data: Snapshot =
        serde_json::from_value(local).map_err(|_| "Неверные локальные данные")?;
    let mut previous = None;
    if file.try_exists().map_err(|_| "Нет доступа к папке")? {
        if file.metadata().map_err(|_| "Нет доступа к файлу")?.len() > 8_000_000 {
            return Err("Файл больше 8 МБ".into());
        }
        let bytes = std::fs::read(&file).map_err(|_| "Не удалось прочитать файл")?;
        let remote = serde_json::from_slice(&bytes)
            .map_err(|_| "Повреждён файл синхронизации, запись отменена")?;
        data.merge(remote);
        previous = Some(bytes);
    }
    data.clean();
    let encoded = serde_json::to_vec(&data).map_err(|_| "Не удалось сохранить данные")?;
    if encoded.len() > 8_000_000 {
        return Err("Файл больше 8 МБ".into());
    }
    if previous.as_deref() == Some(&encoded[..]) {
        return Ok(serde_json::to_value(data).unwrap());
    }
    let tmp = folder.join(format!(".vertune-sync-{}.tmp", std::process::id()));
    let mut f = std::fs::File::create_new(&tmp).map_err(|_| "Не удалось создать временный файл")?;
    use std::io::Write;
    let write = f.write_all(&encoded).is_ok() && f.sync_all().is_ok();
    drop(f);
    if !write || std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(tmp);
        return Err("Не удалось обновить общий файл".into());
    }
    Ok(serde_json::to_value(data).unwrap())
}
#[test]
fn shared_merge() {
    use serde_json::json;
    let f = std::env::temp_dir().join(format!("sync-vertune-{}", std::process::id()));
    std::fs::create_dir_all(&f).unwrap();
    let dir = f.to_str().unwrap();
    let a = json!({"marks":{"https://a.org":{"time":1,"value":"A"}},"prefs":{"bg":{"time":3,"value":"ocean"}}});
    sync(dir, a.clone()).unwrap();
    let b = json!({"marks":{"https://a.org":{"time":5,"value":"","deleted":true},"https://b.org":{"time":2,"value":"B"}},"prefs":{"bg":{"time":2,"value":"dusk"}}});
    sync(dir, b).unwrap();
    let m = sync(dir, a).unwrap();
    assert_eq!(m["marks"]["https://a.org"]["deleted"], true);
    assert_eq!(m["prefs"]["bg"]["value"], "ocean");
    assert_eq!(m["marks"]["https://b.org"]["value"], "B");
    std::fs::remove_dir_all(f).unwrap()
}

#[test]
fn new_built_in_backgrounds_are_syncable() {
    for value in ["aurora", "orbit"] {
        let mut snapshot = Snapshot::default();
        snapshot.prefs.insert("bg".into(), Entry { time: 1, value: value.into(), deleted: false });
        snapshot.clean();
        assert_eq!(snapshot.prefs.get("bg").map(|entry| entry.value.as_str()), Some(value));
    }
}
