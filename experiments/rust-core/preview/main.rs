#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod model;
#[cfg(all(windows, not(test)))]
mod windows;

#[cfg(all(windows, not(test)))]
fn main() -> std::process::ExitCode {
    #[cfg(feature = "windows-fixture-tray")]
    {
        // This exact opt-in is required even when the feature was built.
        let mut args = std::env::args_os().skip(1);
        return windows::run(
            args.next().as_deref() == Some(std::ffi::OsStr::new("--tray"))
                && args.next().is_none(),
        );
    }
    #[cfg(not(feature = "windows-fixture-tray"))]
    windows::run(false)
}

#[cfg(all(not(windows), not(test)))]
fn main() -> std::process::ExitCode {
    eprintln!("The offline fixture window is available on Windows only.");
    std::process::ExitCode::FAILURE
}
