use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() -> std::io::Result<()> {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let embedded_zip = out_dir.join("payload.zip");

    println!("cargo:rerun-if-env-changed=KINETIK_PAYLOAD_ZIP");
    if let Ok(payload_path) = env::var("KINETIK_PAYLOAD_ZIP")
        && !payload_path.trim().is_empty()
    {
        let src = Path::new(payload_path.trim());
        println!("cargo:rerun-if-changed={}", src.display());
        fs::copy(src, &embedded_zip)?;
    } else {
        // Minimal valid empty ZIP archive (22-byte End-of-Central-Directory record)
        // so `cargo check --workspace` succeeds cleanly without pre-packing binaries.
        const EMPTY_ZIP: [u8; 22] = [
            0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        fs::write(&embedded_zip, EMPTY_ZIP)?;
    }

    let assets =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("Cargo sets the manifest directory"))
            .join("../../assets/brand");
    let icon = assets.join("kinetik_app.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resources = winres::WindowsResource::new();
        let rc = env::var_os("PATH")
            .and_then(|paths| env::split_paths(&paths).find(|path| path.join("rc.exe").is_file()))
            .or_else(|| {
                let sdk =
                    PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
                let mut versions: Vec<_> = fs::read_dir(sdk)
                    .ok()?
                    .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                    .collect();
                versions.sort();
                versions
                    .into_iter()
                    .rev()
                    .map(|version| version.join("x64"))
                    .find(|path| path.join("rc.exe").is_file())
            });
        if let Some(rc) = rc {
            resources.set_toolkit_path(&rc.to_string_lossy());
        }
        resources
            .set_icon(&icon.to_string_lossy())
            .set("ProductName", "Kinetik Wall Setup")
            .set("CompanyName", "Kinetik Labs")
            .set(
                "FileDescription",
                concat!("Kinetik Wall v", env!("CARGO_PKG_VERSION"), " Installer"),
            );
        resources.compile()?;
    }
    Ok(())
}
