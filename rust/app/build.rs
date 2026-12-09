//! Gives `winsur.exe` the Winsur icon (Explorer, Start, the installer): `build/icon.ico`, made
//! by `scripts/make-icon.ps1`, is compiled into the program's resources.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let icon = manifest.join("../../build/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = icon.canonicalize().expect("build/icon.ico exists");
    // Icon id 1: the lowest id is the one Windows shows for the program.
    let rc = format!(
        "1 ICON \"{}\"\n",
        icon.display()
            .to_string()
            .trim_start_matches(r"\\?\")
            .replace('\\', "\\\\")
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("winsur.rc");
    std::fs::write(&out, rc).expect("write winsur.rc");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_required()
        .expect("compile the icon resource (needs the Windows SDK's rc.exe)");
}
