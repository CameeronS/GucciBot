//! The server has the version of the app it's released with.

fn main() {
    const FILE: &str = "../app/tauri.conf.json";
    println!("cargo::rerun-if-changed={FILE}");
    let conf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    println!("cargo::rustc-env=GUCCIBOT_VERSION={}", conf["version"].as_str().unwrap());
}
