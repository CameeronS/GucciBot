use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        // Says it's made with the same tools as the Swift app, so macOS gives its windows and buttons the same
        // look and places. FluidAudio needs a recent macOS anyway.
        println!("cargo:rustc-link-arg=-Wl,-platform_version,macos,15.0,15.0");
        build_ears();
    }
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=Info.plist");
    tauri_build::build()
}

/// The Swift part, always optimized. It's big, so all builds in a target folder share one,
/// or multiple worktrees can share one via `GUCCIBOT_SWIFT_CACHE`.
fn build_ears() {
    println!("cargo:rerun-if-changed=mac");
    println!("cargo:rerun-if-env-changed=GUCCIBOT_SWIFT_CACHE");
    let folder = env::var_os("GUCCIBOT_SWIFT_CACHE").filter(|it| !it.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let out = env::var("OUT_DIR").unwrap();
        let build = Path::new(&out).ancestors().find(|it| it.ends_with("build")).unwrap();
        build.ancestors().nth(2).unwrap().join("swift")
    });
    let swift = |more: &[&str]| {
        let mut swift = Command::new("swift");
        swift
            .args(["build", "--package-path", "mac", "-c", "release", "-Xswiftc", "-Osize", "--scratch-path"])
            .arg(&folder)
            .args(more);
        let done = swift.output().expect("Swift, which comes with Xcode");
        let said = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{said}{}", String::from_utf8_lossy(&done.stderr));
        said.trim().to_string()
    };
    swift(&[]);
    println!("cargo:rustc-link-search=native={}", swift(&["--show-bin-path"]));
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=Ears");
}
