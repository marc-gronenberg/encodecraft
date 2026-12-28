#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    if let Err(error) = encodecraft_app::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
