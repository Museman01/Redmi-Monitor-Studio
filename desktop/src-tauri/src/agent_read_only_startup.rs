//! Opt-in native Agent reader. This builder exposes only selection, connection
//! and reads on a provisioned TLS route. The normal app, legacy ADB/BLE/HDR
//! writes and offline-preview IPC are never installed here.
use std::{ffi::OsString, path::PathBuf};

#[derive(Debug, Eq, PartialEq)]
pub enum Intent { Default, ReadOnly(PathBuf), Invalid }

pub fn command_line() -> Intent { parse(std::env::args_os().skip(1)) }

fn parse(args: impl IntoIterator<Item = OsString>) -> Intent {
    let args: Vec<_> = args.into_iter().collect();
    let flag = "--agent-read-only-config";
    if !args.iter().any(|a| a == flag || a.to_string_lossy().starts_with("--agent-read-only-config=")) {
        return Intent::Default;
    }
    match &args[..] {
        [mode, path] if mode == flag && !path.is_empty() && !path.to_string_lossy().starts_with('-') =>
            Intent::ReadOnly(PathBuf::from(path)),
        _ => Intent::Invalid,
    }
}

pub fn run(path: Option<PathBuf>) {
    use crate::{AgentSelectionOwner, agent_worker::AgentWorker};
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    let owner = AgentSelectionOwner::default();
    #[cfg(windows)]
    let installed = path.and_then(|path| {
        let route = redmi_wire_core::agent_provider::deployment::Deployment::load_selected(&path).ok()?;
        AgentWorker::install_tls(&owner, 1, route.scope, route.route, route.tls_name, route.private_ca_der).ok()
    });
    #[cfg(not(windows))]
    let installed: Option<AgentWorker> = { drop(path); None };
    let ready = installed.is_some();
    let worker = installed.unwrap_or_default();
    let power_owner = owner.clone();
    let power_worker = worker.clone();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let result = tauri::Builder::default()
        .manage(owner)
        .manage(worker)
        .setup(move |app| {
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Redmi Monitor Studio · Agent 只读")
                .inner_size(1040.0, 760.0)
                .min_inner_size(680.0, 520.0)
                .incognito(true)
                .initialization_script(format!(
                    "Object.defineProperty(window, '__RMS_AGENT_READ_ONLY__', {{value:{ready},writable:false,configurable:false}});"
                ))
                .build()?;
            let _ = crate::lifecycle::install_power_observer(&window, move || {
                if let Ok(status) = power_owner.status() {
                    let _ = power_owner.cancel(status.revision, status.generation);
                }
                power_worker.notify_retire();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            crate::agent_selection_status, crate::select_agent_candidate, crate::cancel_agent_selection,
            crate::connect_selected_agent, crate::refresh_agent_dashboard, crate::read_agent_picture,
        ])
        .run(context);
    if result.is_err() { std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::{parse, Intent};
    fn mode(args: &[&str]) -> Intent { parse(args.iter().copied().map(std::ffi::OsString::from)) }

    #[test]
    fn malformed_read_only_argument_never_falls_back_to_the_normal_app() {
        assert_eq!(mode(&[]), Intent::Default);
        assert_eq!(mode(&["--agent-read-only-config", "my route.json"]), Intent::ReadOnly("my route.json".into()));
        for args in [
            vec!["--agent-read-only-config"], vec!["--agent-read-only-config=foo"],
            vec!["--agent-read-only-config", "--bad"], vec!["extra", "--agent-read-only-config", "test.json"],
        ] { assert_eq!(mode(&args), Intent::Invalid); }
    }
}
