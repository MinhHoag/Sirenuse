#[path = "crates/sirenuse-core/src/icon.rs"]
mod icon;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=crates/sirenuse-core/src/sirenuse.png");
    println!("cargo:rerun-if-changed=crates/sirenuse-core/src/icon.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let major = env::var("CARGO_PKG_VERSION_MAJOR").expect("CARGO_PKG_VERSION_MAJOR");
    let minor = env::var("CARGO_PKG_VERSION_MINOR").expect("CARGO_PKG_VERSION_MINOR");
    let patch = env::var("CARGO_PKG_VERSION_PATCH").expect("CARGO_PKG_VERSION_PATCH");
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
    let rc_content = format!(
        "1 ICON \"sirenuse.ico\"\n\
         \n\
         1 VERSIONINFO\n\
         FILEVERSION {major},{minor},{patch},0\n\
         PRODUCTVERSION {major},{minor},{patch},0\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
             BLOCK \"StringFileInfo\"\n\
             BEGIN\n\
                 BLOCK \"040904b0\"\n\
                 BEGIN\n\
                     VALUE \"CompanyName\", \"Sirenuse\\0\"\n\
                     VALUE \"FileDescription\", \"Sirenuse\\0\"\n\
                     VALUE \"FileVersion\", \"{version}\\0\"\n\
                     VALUE \"InternalName\", \"sirenuse.exe\\0\"\n\
                     VALUE \"OriginalFilename\", \"sirenuse.exe\\0\"\n\
                     VALUE \"ProductName\", \"Sirenuse\\0\"\n\
                     VALUE \"ProductVersion\", \"{version}\\0\"\n\
                 END\n\
             END\n\
             BLOCK \"VarFileInfo\"\n\
             BEGIN\n\
                 VALUE \"Translation\", 0x0409, 1200\n\
             END\n\
         END\n"
    );
    fs::write(out.join("icon.rc"), rc_content).unwrap();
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
