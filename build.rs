// Bundle the ICO and Windows version metadata even when the SDK tools aren't on PATH.
// windows/vertune.res is the Microsoft resource stream compiled from windows/vertune.rc.
fn main() {
    println!("cargo:rerun-if-changed=windows/vertune.res");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let res = root.join("windows/vertune.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=vertune={}", res.display());
    } else {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("vertune.res.o");
        let tool = std::env::var("WINDRES").unwrap_or_else(|_| {
            if cfg!(windows) {
                "windres".into()
            } else {
                "x86_64-w64-mingw32-windres".into()
            }
        });
        let status = std::process::Command::new(tool)
            .args(["-J", "res", "-O", "coff", "-i"])
            .arg(res)
            .arg("-o")
            .arg(&out)
            .status()
            .expect("MinGW windres");
        assert!(status.success());
        println!("cargo:rustc-link-arg-bin=vertune={}", out.display());
    }
}
