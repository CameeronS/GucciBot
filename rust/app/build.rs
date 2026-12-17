fn main() {
    // Says it's made with the same tools as the Swift app, so macOS gives its windows and buttons the same
    // look and places.
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rustc-link-arg-bins=-Wl,-platform_version,macos,11.0,15.0");
    }
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=Info.plist");
    tauri_build::build()
}
