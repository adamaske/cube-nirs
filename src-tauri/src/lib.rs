pub mod error;
pub mod events;
pub mod pyfmt;
pub mod scramble;
pub mod session;
pub mod subject_window;
pub mod triggers;
pub mod utils;

use std::time::Duration;

use tauri::{Manager, RunEvent, WindowEvent};

use session::commands;
use session::state::SessionState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tao=error,wry=warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(SessionState::default())
        .invoke_handler(tauri::generate_handler![
            commands::project_dir_get,
            commands::project_dir_set,
            commands::config_get,
            commands::config_set,
            commands::next_session_number,
            commands::lsl_status,
            commands::audio_status,
            commands::session_start,
            commands::session_advance,
            commands::session_dnf,
            commands::session_abort,
            commands::session_snapshot,
            commands::sessions_list,
            commands::session_log,
            commands::monitors_list,
            commands::subject_window_show,
            commands::subject_window_hide,
            commands::app_quit,
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            app.state::<SessionState>().load(config_dir);
            if let Err(e) = subject_window::show(app.handle(), None) {
                tracing::warn!("subject display not shown: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let app = window.app_handle();
            match window.label() {
                // Alt-F4 on monitor 2 must not disturb a session.
                subject_window::LABEL => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                "main" => {
                    if app.state::<SessionState>().is_live() {
                        api.prevent_close();
                        events::emit(app, events::AppEvent::AppCloseBlocked);
                    } else if let Some(subject) = app.get_webview_window(subject_window::LABEL) {
                        let _ = subject.destroy();
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building cube-nirs")
        .run(|app, event| {
            if let RunEvent::ExitRequested { .. } = event {
                app.state::<SessionState>().shutdown(Duration::from_secs(2));
            }
        });
}
