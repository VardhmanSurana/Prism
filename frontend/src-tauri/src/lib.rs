use tauri::Manager;
#[cfg(desktop)]
use tauri_plugin_shell::ShellExt;

struct SidecarState(std::sync::Mutex<Option<tauri_plugin_shell::process::CommandChild>>);

#[cfg(desktop)]
fn is_backend_already_listening() -> bool {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 8269);
    TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

#[cfg(desktop)]
fn spawn_backend(app: &tauri::App) {
    // Only spawn the Rust backend sidecar if port 8269 is not already active
    if !is_backend_already_listening() {
        match app.shell().sidecar("prism-backend-rust") {
            Ok(sidecar_command) => match sidecar_command.spawn() {
                Ok((_rx, child)) => {
                    let state = app.state::<SidecarState>();
                    if let Ok(mut guard) = state.0.lock() {
                        *guard = Some(child);
                    };
                }
                Err(err) => {
                    log::warn!("Could not spawn prism-backend-rust sidecar: {}", err);
                }
            },
            Err(err) => {
                log::warn!(
                    "Sidecar binary prism-backend-rust not configured or missing: {}",
                    err
                );
            }
        }
    } else {
        log::info!("Backend already listening on 127.0.0.1:8269; skipping sidecar spawn");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  let app = tauri::Builder::default()
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_fs::init())
    .plugin(tauri_plugin_shell::init())
    .plugin(tauri_plugin_updater::Builder::new().build())
    .plugin(tauri_plugin_process::init())
    .plugin(tauri_plugin_notification::init())
    .manage(SidecarState(std::sync::Mutex::new(None)))
    .setup(|app| {
      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }

      #[cfg(desktop)]
      spawn_backend(app);

      #[cfg(mobile)]
      log::info!("Mobile target detected; skipping desktop sidecar spawn (connects to remote/LAN Prism backend)");

      Ok(())
    })
    .build(tauri::generate_context!())
    .expect("error while building tauri application");

  app.run(|app_handle, event| {
    if let tauri::RunEvent::Exit = event {
      let state = app_handle.state::<SidecarState>();
      let child_opt = state.0.lock().ok().and_then(|mut guard| guard.take());
      if let Some(child) = child_opt {
        let _ = child.kill();
      }
    }
  });
}
