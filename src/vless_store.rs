//! Private VLESS settings for the Windows normal profile. Never serialize this
//! file into state.json, backups, logs, or diagnostics. Callers must serialize
//! mutations with the profile lease and must not persist private-mode settings.
#![cfg(windows)]

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Write},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, Prefix},
    ptr,
};

const STORE: &str = "vpn-settings.dpapi";
const PENDING: &str = "vpn-settings.dpapi.next";
const LIMIT: usize = 4 * 1024 * 1024;
const SEALED_LIMIT: usize = LIMIT + 64 * 1024;
const BAD_DIR: &str = "VPN profile directory is not available";
const BAD_FILE: &str = "VPN settings file is not available";
const BAD_DATA: &str = "VPN settings are invalid or too large";
const BAD_DPAPI: &str = "Windows could not protect or unlock VPN settings";

const OPEN_REPARSE: u32 = 0x0020_0000;
const DIR_OPEN: u32 = 0x0200_0000;
const REPARSE: u32 = 0x400;
const READ_ATTR: u32 = 0x80;
const DELETE: u32 = 0x10000;
const READ_WRITE_SHARE: u32 = 3;
const UI_FORBIDDEN: u32 = 1;

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(input: *const Blob, description: *const u16, entropy: *const Blob,
        reserved: *mut c_void, prompt: *mut c_void, flags: u32, output: *mut Blob) -> i32;
    fn CryptUnprotectData(input: *const Blob, description: *mut *mut u16, entropy: *const Blob,
        reserved: *mut c_void, prompt: *mut c_void, flags: u32, output: *mut Blob) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(pointer: *mut c_void) -> *mut c_void;
    fn SetFileInformationByHandle(file: *mut c_void, class: i32,
        buffer: *const c_void, bytes: u32) -> i32;
}

struct LocalBlob(Blob, bool);
impl Drop for LocalBlob {
    fn drop(&mut self) {
        if self.0.data.is_null() { return; }
        // DPAPI owns the allocation; wipe plaintext in that allocation before
        // releasing it. The plaintext Vec returned by load belongs to its caller.
        unsafe {
            if self.1 {
                for i in 0..self.0.len as usize {
                    self.0.data.add(i).write_volatile(0);
                }
            }
            LocalFree(self.0.data.cast());
        }
    }
}

fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>, &'static str> {
    let (in_limit, out_limit) = if protect { (LIMIT, SEALED_LIMIT) } else { (SEALED_LIMIT, LIMIT) };
    if input.is_empty() || input.len() > in_limit { return Err(BAD_DATA); }
    let input = Blob { data: input.as_ptr().cast_mut(), len: input.len() as u32 };
    let mut result = LocalBlob(Blob { data: ptr::null_mut(), len: 0 }, !protect);
    // No machine-wide flag, prompt, description, or optional app-specific key.
    // These are synchronous calls; DPAPI never mutates the input buffer.
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, ptr::null(), ptr::null(), ptr::null_mut(),
                ptr::null_mut(), UI_FORBIDDEN, &mut result.0)
        } else {
            CryptUnprotectData(&input, ptr::null_mut(), ptr::null(), ptr::null_mut(),
                ptr::null_mut(), UI_FORBIDDEN, &mut result.0)
        }
    };
    if ok == 0 { return Err(BAD_DPAPI); }
    if result.0.data.is_null() || result.0.len == 0 || result.0.len as usize > out_limit {
        return Err(BAD_DATA);
    }
    Ok(unsafe { std::slice::from_raw_parts(result.0.data, result.0.len as usize) }.to_vec())
}

// Keep directories open without sharing DELETE until the operation completes:
// do not traverse junctions/symlinks or let a concurrent rename swap a parent.
fn guard_dir(dir: &Path) -> Result<Vec<File>, &'static str> {
    let mut components = dir.components();
    let local = matches!(components.next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    if !local || components.next() != Some(Component::RootDir) ||
       !components.all(|c| matches!(c, Component::Normal(s) if !s.encode_wide().any(|u| u == b':' as u16))) {
        return Err(BAD_DIR);
    }
    let mut chain: Vec<_> = dir.ancestors().collect();
    if chain.len() < 2 { return Err(BAD_DIR); }
    chain.reverse();
    let mut handles = Vec::new();
    for ancestor in chain {
        let handle = OpenOptions::new().access_mode(READ_ATTR)
            .share_mode(READ_WRITE_SHARE).custom_flags(OPEN_REPARSE | DIR_OPEN)
            .open(ancestor).map_err(|_| BAD_DIR)?;
        let m = handle.metadata().map_err(|_| BAD_DIR)?;
        if !m.is_dir() || m.file_attributes() & REPARSE != 0 { return Err(BAD_DIR); }
        handles.push(handle);
    }
    Ok(handles)
}

fn regular(file: &File) -> Result<std::fs::Metadata, &'static str> {
    let meta = file.metadata().map_err(|_| BAD_FILE)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 { return Err(BAD_FILE); }
    Ok(meta)
}

fn existing(path: &Path, access: u32) -> Result<Option<File>, &'static str> {
    let result = OpenOptions::new().access_mode(access).share_mode(1)
        .custom_flags(OPEN_REPARSE).open(path);
    match result {
        Ok(f) => { regular(&f)?; Ok(Some(f)) }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(BAD_FILE),
    }
}

// Operate on the exact already-validated file, not a possibly swapped name.
fn unlink(f: &File) -> Result<(), &'static str> {
    let delete: u8 = 1; // FILE_DISPOSITION_INFO::DeleteFile (BOOLEAN)
    let ok = unsafe { SetFileInformationByHandle(f.as_raw_handle(), 4, (&delete as *const u8).cast(), 1) };
    if ok != 0 { Ok(()) } else { Err(BAD_FILE) }
}

fn remove(path: &Path) -> Result<(), &'static str> {
    if let Some(f) = existing(path, DELETE | READ_ATTR)? { unlink(&f)?; }
    Ok(())
}

#[repr(C)]
struct RenameInfo {
    replace: u32, // zero-initialized union, ReplaceIfExists=TRUE in its first byte
    root: *mut c_void,
    len: u32,
    filename: [u16; 1],
}

// Use the open staging handle so even a same-user process cannot swap the
// source between close and rename. Replacing a directory entry never writes
// through an existing hard link or junction to some other file.
fn publish(staged: &File, dest: &Path) -> Result<(), &'static str> {
    let name: Vec<u16> = dest.as_os_str().encode_wide().collect();
    if name.len() > 32767 || name.contains(&0) { return Err(BAD_DIR); }
    let bytes = (offset_of!(RenameInfo, filename) + (name.len() + 1) * 2).max(size_of::<RenameInfo>());
    let mut aligned = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let info = aligned.as_mut_ptr().cast::<RenameInfo>();
    // Heap buffer is pointer-aligned and contains enough space for the full
    // variable-length FILE_RENAME_INFO, including an optional trailing NUL.
    unsafe {
        (*info).replace = 1;
        (*info).len = (name.len() * 2) as u32;
        let dst = info.cast::<u8>().add(offset_of!(RenameInfo, filename)).cast::<u16>();
        ptr::copy_nonoverlapping(name.as_ptr(), dst, name.len());
        if SetFileInformationByHandle(staged.as_raw_handle(), 3, info.cast(), bytes as u32) == 0 {
            return Err(BAD_FILE);
        }
    }
    Ok(())
}

/// Load only the current Windows user's protected settings. Absence is not an
/// error; a corrupt blob is never treated as an empty profile.
pub fn load(dir: &Path) -> Result<Option<Vec<u8>>, &'static str> {
    let _parents = guard_dir(dir)?;
    let Some(f) = existing(&dir.join(STORE), 0x8000_0000)? else { return Ok(None); };
    if regular(&f)?.len() > SEALED_LIMIT as u64 { return Err(BAD_DATA); }
    let mut sealed = Vec::new();
    f.take(SEALED_LIMIT as u64 + 1).read_to_end(&mut sealed).map_err(|_| BAD_FILE)?;
    dpapi(&sealed, false).map(Some)
}

/// Seal first, then stage only ciphertext and atomically replace the store.
/// Requires an existing profile directory and exclusive application writer.
pub fn save(dir: &Path, plaintext: &[u8]) -> Result<(), &'static str> {
    let _parents = guard_dir(dir)?;
    let sealed = dpapi(plaintext, true)?;
    let dest = dir.join(STORE);
    drop(existing(&dest, READ_ATTR)?); // Reject unexpected file types.
    let path = dir.join(PENDING);
    remove(&path)?; // Only a sealed staging file can remain after a crash.
    let mut staged = OpenOptions::new()
        .write(true).access_mode(0x4000_0000 | DELETE | READ_ATTR).create_new(true)
        .share_mode(0).custom_flags(OPEN_REPARSE)
        .open(&path).map_err(|_| BAD_FILE)?;
    let result = staged.write_all(&sealed).and_then(|_| staged.sync_all())
        .map_err(|_| BAD_FILE).and_then(|_| publish(&staged, &dest));
    if result.is_err() { let _ = unlink(&staged); }
    result
}

/// Also remove any sealed staging file left after a previous process crashed.
pub fn forget(dir: &Path) -> Result<(), &'static str> {
    let _parents = guard_dir(dir)?;
    remove(&dir.join(STORE))?;
    remove(&dir.join(PENDING))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let d = std::env::temp_dir().join(format!("vertune-dpapi-test-{}-{}",
                std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    #[test]
    fn roundtrip_replace_forget() {
        let d = Scratch::new();
        let dummy = b"SYNTHETIC_OFFLINE_SETTINGS_NOT_A_SUBSCRIPTION";
        assert!(load(&d.0).unwrap().is_none());
        save(&d.0, dummy).unwrap();
        let stored = fs::read(d.0.join(STORE)).unwrap();
        assert!(!stored.windows(dummy.len()).any(|s| s == dummy));
        assert!(load(&d.0).unwrap().as_deref() == Some(&dummy[..]));
        save(&d.0, b"second synthetic fixture").unwrap();
        assert!(load(&d.0).unwrap().as_deref() == Some(&b"second synthetic fixture"[..]));
        fs::copy(d.0.join(STORE), d.0.join(PENDING)).unwrap();
        forget(&d.0).unwrap();
        forget(&d.0).unwrap();
        assert!(load(&d.0).unwrap().is_none());
        assert!(!d.0.join(PENDING).exists());
    }
    #[test]
    fn corrupt_oversized_and_unexpected_types_fail_closed() {
        let d = Scratch::new();
        fs::write(d.0.join(STORE), b"this is not DPAPI").unwrap();
        assert!(load(&d.0).is_err());
        assert!(save(&d.0, &vec![0; LIMIT+1]).is_err());
        assert!(fs::read(d.0.join(STORE)).unwrap() == b"this is not DPAPI");
        File::create(d.0.join(STORE)).unwrap().set_len(SEALED_LIMIT as u64 + 1).unwrap();
        assert!(load(&d.0).is_err());
        fs::remove_file(d.0.join(STORE)).unwrap();
        fs::create_dir(d.0.join(STORE)).unwrap();
        assert!(save(&d.0, b"synthetic").is_err());
        assert!(forget(&d.0).is_err());
        assert!(d.0.join(STORE).is_dir());
        assert!(load(Path::new("relative-profile")).is_err());
    }
}
