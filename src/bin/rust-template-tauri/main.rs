// Prevents an extra console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Standard
use std::path::Path;
use std::process::ExitCode;

// crates.io
use tauri::{Emitter, Listener, Manager};

// Custom library
use rust_template::configs;
use rust_template::logger::*; // debug, error, info, trace, warn

mod commands;

fn main() -> ExitCode {
    let mut logger = Logger::in_dir(Path::new(DEFAULT_LOG_DIR));
    let _guard = logger.get_guard();
    let app_info = format!("{} v{}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    info!("Start {}", app_info);
    let result = configs::init(Path::new(configs::DEFAULT_PATH))
        .map_err(|e| e.as_u8())
        .and_then(|main_config| {
            debug!("Loaded config: \n{:#?}", main_config);
            logger.reconfig(main_config.logger).map_err(|e| e.as_u8())?;
            let event_rx = logger.take_event_receiver();
            tauri::Builder::default()
                .manage(commands::SimulationState::new())
                .invoke_handler(tauri::generate_handler![
                    commands::start,
                    commands::stop,
                    #[cfg(debug_assertions)]
                    commands::open_devtools
                ])
                .setup(move |app| {
                    let window = app.get_webview_window("main").unwrap();
                    let title: String = env!("CARGO_BIN_NAME")
                        .split('-')
                        .map(|w| {
                            let mut c = w.chars();
                            c.next()
                                .unwrap()
                                .to_uppercase()
                                .chain(c)
                                .collect::<String>()
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    window.set_title(&title)?;
                    if let Some(mut rx) = event_rx {
                        let handle = app.handle().clone();
                        let (tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
                        handle.once("log-ready", move |_| {
                            let _ = tx.send(());
                        });
                        tauri::async_runtime::spawn(async move {
                            let _ = ready_rx.await;
                            while let Some(record) = rx.recv().await {
                                let _ = handle.emit("log", &record);
                            }
                        });
                    }
                    Ok(())
                })
                .run(tauri::generate_context!())
                .map_err(|e| {
                    error!("Tauri runtime error: {}", e);
                    10u8 // ErrorCode uses 1-3 and ThreadErrorCode uses 4-9
                })
        });
    info!("Exit {}", app_info);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    }
}
