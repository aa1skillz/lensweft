#[cfg(windows)]
fn main() -> std::process::ExitCode {
    lensweft_browser::live_note_main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("live-note requires Windows");
    std::process::ExitCode::FAILURE
}
