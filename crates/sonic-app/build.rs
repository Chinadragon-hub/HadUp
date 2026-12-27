use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/hadup.ico");
    println!("cargo:rerun-if-changed=../../assets/hadup_icon.png");

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let ico_path = Path::new("../../assets/hadup.ico");
    if !ico_path.exists() {
        return;
    }
    let ico_abs = std::fs::canonicalize(ico_path).unwrap();
    let ico_str = ico_abs.to_string_lossy().replace('\\', "/");

    let rc_path = Path::new(&out_dir).join("hadup.rc");
    let obj_path = Path::new(&out_dir).join("hadup_res.o");
    std::fs::write(&rc_path, format!("1 ICON \"{ico_str}\"\n")).expect("write rc");

    // Compile Windows icon resource with w64devkit windres (GNU toolchain)
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        if let Ok(status) = Command::new("windres")
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj_path)
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg={}", obj_path.display());
            }
        }
    } else if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // MSVC fallback: use rc.exe if present in PATH
        let res_path = Path::new(&out_dir).join("hadup_res.res");
        if let Ok(status) = Command::new("rc")
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg={}", res_path.display());
            }
        }
    }
}
