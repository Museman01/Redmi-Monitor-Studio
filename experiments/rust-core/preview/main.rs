#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod model;
#[cfg(all(windows, not(test)))]
mod windows;

#[cfg(all(windows, not(test)))]
fn main() -> std::process::ExitCode {
    windows::run()
}

#[cfg(all(not(windows), not(test)))]
fn main() -> std::process::ExitCode {
    eprintln!("The offline fixture window is available on Windows only.");
    std::process::ExitCode::FAILURE
}
