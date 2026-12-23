#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    guccibot_server::commands::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("guccibot-server is for Linux. On a Mac or PC, GucciBot itself is the home.");
}
