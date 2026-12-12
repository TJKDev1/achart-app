//! Embeds the brand icon and the version info in the Windows `.exe` (ADR 0005). Other systems
//! take the app's icon from its bundle or `.desktop` file, which the installers add (#4), so on
//! them this does nothing.

/// Compiles a resource file with the icon and version info, and links it into the `.exe`.
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    // The script runs on the host, so check the target: a Windows host can build for others.
    if std::env::var_os("CARGO_CFG_TARGET_OS").is_none_or(|os| os != "windows") {
        return Ok(());
    }
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/brand/achart.ico");
    println!("cargo::rerun-if-changed={icon}");
    // The version comes from Cargo.toml, which winresource reads by default.
    winresource::WindowsResource::new()
        .set_icon(icon)
        .set("ProductName", "AChart")
        .set("FileDescription", "AChart")
        .set("OriginalFilename", "achart.exe")
        .compile()
}

/// Does nothing: only a Windows host builds the resource file.
#[cfg(not(windows))]
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
}
