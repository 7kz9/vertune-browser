//! Only the exact publisher-supplied Windows executable is accepted as bundled.
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(serde::Deserialize)]
struct Pinned {
    version: &'static str,
    exe_size: usize,
    exe_sha256: &'static str,
}
fn pinned() -> &'static Pinned {
    static SPEC: OnceLock<Pinned> = OnceLock::new();
    SPEC.get_or_init(|| serde_json::from_str(include_str!("../release/xray-win64.json"))
        .expect("valid publisher release specification"))
}

pub fn candidate() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("Xray").join("xray.exe");
    // A corrupted, unreadable or substituted bundled file should not silently
    // cause a fallback to any other executable on the machine.
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(path),
    }
}
pub fn version() -> &'static str { pinned().version }

const BAD_CORE: &str = "Встроенное ядро Xray повреждено или заменено. Распакуйте пакет Vertune заново.";

pub fn verify(path: &Path) -> Result<File, &'static str> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let attrs = path.symlink_metadata().map_err(|_| BAD_CORE)?;
    if !attrs.is_file() || attrs.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(BAD_CORE);
    }
    // Hold this read-only handle until CreateProcess has loaded the image.
    // Share read only: prevent concurrent writes or replacement while verifying.
    let f = OpenOptions::new().read(true).share_mode(1).open(path).map_err(|_| BAD_CORE)?;
    if f.metadata().map_err(|_| BAD_CORE)?.len() != pinned().exe_size as u64 {
        return Err(BAD_CORE);
    }
    let mut bytes = Vec::with_capacity(pinned().exe_size);
    (&f).take(pinned().exe_size as u64 + 1).read_to_end(&mut bytes).map_err(|_| BAD_CORE)?;
    if bytes.len() != pinned().exe_size { return Err(BAD_CORE); }
    let digest = sha256(&bytes).ok_or(BAD_CORE)?;
    let hex = digest.iter().map(|b|format!("{b:02x}")).collect::<String>();
    if hex != pinned().exe_sha256 { return Err(BAD_CORE); }
    Ok(f)
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(handle: *mut *mut c_void, algorithm: *const u16,
                                  implementation: *const u16, flags: u32) -> i32;
    fn BCryptHash(handle: *mut c_void, secret: *const u8, secret_size: u32,
                 data: *const u8, data_size: u32, hash: *mut u8, hash_size: u32) -> i32;
    fn BCryptCloseAlgorithmProvider(handle: *mut c_void, flags: u32) -> i32;
}
fn sha256(bytes: &[u8]) -> Option<[u8;32]> {
    let size = u32::try_from(bytes.len()).ok()?;
    let name = [83u16,72,65,50,53,54,0];  // SHA256
    let mut algo = std::ptr::null_mut();
    let mut digest = [0;32];
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut algo,name.as_ptr(),std::ptr::null(),0)<0 { return None; }
        let status=BCryptHash(algo,std::ptr::null(),0,bytes.as_ptr(),size,digest.as_mut_ptr(),32);
        BCryptCloseAlgorithmProvider(algo,0);
        (status >= 0).then_some(digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_hash_matches_known_vector() {
        let digest=sha256(b"abc").expect("Windows SHA-256");
        let s=digest.iter().map(|b|format!("{b:02x}")).collect::<String>();
        assert_eq!(s,"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
