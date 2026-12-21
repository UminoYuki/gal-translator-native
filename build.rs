use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=windows/app.manifest");
    println!("cargo:rerun-if-changed=windows/app.rc");
    println!("cargo:rerun-if-changed=build.rs");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    if target.contains("msvc") {
        let manifest = manifest_dir.join("windows").join("app.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    } else {
        let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("app_res.o");
        let rc = manifest_dir.join("windows").join("app.rc");
        let windres = if target.contains("x86_64") {
            "x86_64-w64-mingw32-windres"
        } else {
            "windres"
        };
        let status = Command::new(windres)
            .arg("-I")
            .arg(manifest_dir.join("windows"))
            .arg(&rc)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&out)
            .status();
        match status {
            Ok(code) if code.success() => {
                println!("cargo:rustc-link-arg-bins={}", out.display());
            }
            Ok(code) => {
                println!("cargo:warning=windres failed with {code}");
            }
            Err(err) => {
                println!("cargo:warning=windres unavailable: {err}");
            }
        }
    }
}
