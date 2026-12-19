use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/dst-drops.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let (resource, status) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!(
            r#"cargo:rustc-link-arg-bin=dst-drops=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"#
        );
        println!("cargo:rustc-link-arg-bin=dst-drops=/MANIFEST:EMBED");
        let resource = out.join("app.res");
        let status = Command::new("rc.exe")
            .arg("/fo")
            .arg(&resource)
            .arg("assets/app.rc")
            .status();
        (resource, status)
    } else {
        let resource = out.join("app.o");
        let status = Command::new("windres.exe")
            .args(["-i", "assets/app.rc", "-O", "coff", "-o"])
            .arg(&resource)
            .status();
        (resource, status)
    };
    assert!(
        status
            .expect("Windows resource compiler unavailable")
            .success(),
        "icon compilation failed"
    );
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}
