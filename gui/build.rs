use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=window.rc");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("window.res");
    let sdk = PathBuf::from(env::var_os("WindowsSdkDir").unwrap_or_else(|| {
        PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap())
            .join("Windows Kits/10")
            .into_os_string()
    }));
    let mut compilers: Vec<_> = fs::read_dir(sdk.join("bin"))
        .expect("Windows SDK bin")
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    compilers.sort();
    let status = Command::new(compilers.last().expect("Windows SDK rc.exe"))
        .args(["/nologo", "/c65001", "/fo"])
        .arg(&out)
        .arg("window.rc")
        .status()
        .unwrap();
    assert!(status.success(), "resource compilation failed");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
