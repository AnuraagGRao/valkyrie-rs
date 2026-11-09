use std::env;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=valkyrie.rc");
    println!("cargo:rerun-if-changed=assets/valkyrie.ico");

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let out_dir = env::var("OUT_DIR").unwrap();
        let res_path = format!("{}/valkyrie.o", out_dir);

        let status = Command::new("windres")
            .args(["valkyrie.rc", "-O", "coff", "-o", &res_path])
            .status();

        if let Ok(s) = status {
            if s.success() {
                println!("cargo:rustc-link-arg-bins={}", res_path);
            }
        }
    }
}

