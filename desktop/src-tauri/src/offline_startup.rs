//! Offline Windows preview/smoke entry point. This builder never registers
//! the real app's setup hook, device IPC, listeners, watchers or plugins.
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "offline-preview";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Start { Preview, Smoke }

pub fn command_line() -> Option<Start> {
    select(std::env::args_os().skip(1))
}

fn select(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<Start> {
    let mut mode = None;
    for arg in args {
        if arg == "--offline-ui-smoke" { return Some(Start::Smoke); }
        if arg == "--offline-ui-preview" { mode = Some(Start::Preview); }
    }
    mode
}

#[tauri::command]
fn offline_preview_ready(window: WebviewWindow, mode: tauri::State<'_, Start>) {
    if window.label() == LABEL && *mode.inner() == Start::Smoke {
        window.app_handle().exit(65);
    }
}

pub fn run(mode: Start) {
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let result = tauri::Builder::default()
        .manage(mode)
        .setup(|app| {
            WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
                .title("Redmi Monitor Studio · 离线预览")
                .inner_size(1040.0, 760.0)
                .min_inner_size(680.0, 520.0)
                .incognito(true)
                .initialization_script(
                    "Object.defineProperty(window, '__RMS_OFFLINE_PREVIEW__', {value:true,writable:false,configurable:false});",
                )
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![offline_preview_ready])
        .run(context);
    if result.is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{select, Start};
    fn mode(args: &[&str]) -> Option<Start> {
        select(args.iter().copied().map(std::ffi::OsString::from))
    }

    #[test]
    fn only_explicit_flags_choose_the_inert_native_builder() {
        assert_eq!(mode(&[]), None);
        assert_eq!(mode(&["--offline-ui-preview=true"]), None);
        assert_eq!(mode(&["--offline-ui-preview"]), Some(Start::Preview));
        assert_eq!(mode(&["--offline-ui-preview", "--offline-ui-smoke"]), Some(Start::Smoke));
    }
}
