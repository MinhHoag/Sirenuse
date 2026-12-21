#[path = "crates/sirenuse-core/src/icon.rs"]
mod icon;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=crates/sirenuse-core/src/sirenuse.jpg");
    println!("cargo:rerun-if-changed=crates/sirenuse-core/src/icon.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let frames = [16, 20, 24, 32, 40, 48, 64, 128, 256].map(|size| {
        IcoFrame::as_png(
            &icon::icon_rgba(size),
            size,
            size,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap()
    });
    IcoEncoder::new(fs::File::create(out.join("sirenuse.ico")).unwrap())
        .encode_images(&frames)
        .unwrap();
    fs::write(out.join("icon.rc"), "1 ICON \"sirenuse.ico\"\n").unwrap();
    // Cargo shells often lack the Windows SDK binaries on PATH.
    let rc = env::var_os("ProgramFiles(x86)")
        .and_then(|root| fs::read_dir(PathBuf::from(root).join("Windows Kits/10/bin")).ok())
        .and_then(|dirs| {
            dirs.flatten()
                .map(|d| d.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    let status = Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "icon.rc"])
        .status()
        .expect("Windows SDK resource compiler");
    assert!(status.success(), "compiling Sirenuse icon");
    println!(
        "cargo:rustc-link-arg-bin=sirenuse={}",
        out.join("icon.res").display()
    );
}
