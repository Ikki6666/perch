#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod icons;
#[cfg(all(target_os = "macos", feature = "diagnostics"))]
mod native_qa;
mod update_service;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle,
    Listener, Manager,
};

#[derive(Clone, Default, PartialEq, Eq)]
struct TrayDisplay {
    icon: String,
    show_running: bool,
    show_done: bool,
    running: usize,
    done: usize,
}

fn tray_counts(snapshot: &serde_json::Value) -> (usize, usize) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let mut running = 0;
    let mut done = 0;
    for session in snapshot["sessions"].as_array().into_iter().flatten() {
        match session["status"].as_str().unwrap_or("") {
            "running" | "wait" => running += 1,
            "done" => {
                let ended = session["endedAt"]
                    .as_i64()
                    .or_else(|| session["updatedAt"].as_i64())
                    .unwrap_or(now);
                if now.saturating_sub(ended) <= 30 * 60_000 {
                    done += 1;
                }
            }
            _ => {}
        }
    }
    (running, done)
}

fn refresh_tray(app: &AppHandle, display: &Mutex<TrayDisplay>) {
    let Ok(display) = display.lock() else {
        return;
    };
    let Some(tray) = app.tray_by_id("agent-companion") else {
        return;
    };
    let _ = tray.set_icon_with_as_template(
        Some(icons::tray_icon_with_counts(
            &display.icon,
            display.running,
            display.done,
            display.show_running,
            display.show_done,
        )),
        cfg!(target_os = "macos"),
    );
    let _ = tray.set_tooltip(Some(format!(
        "Perch · 栖伴 · 进行中 {} · 已完成 {}",
        display.running, display.done
    )));
}

fn update_tray_display(
    app: &AppHandle,
    display: &Mutex<TrayDisplay>,
    update: impl FnOnce(&mut TrayDisplay),
) {
    let changed = {
        let Ok(mut current) = display.lock() else {
            return;
        };
        let previous = current.clone();
        update(&mut current);
        *current != previous
    };
    if changed {
        refresh_tray(app, display);
    }
}

fn select_runtime_path(sibling: PathBuf, prepared: PathBuf, debug_build: bool) -> PathBuf {
    if debug_build && prepared.is_file() {
        return prepared;
    }
    if sibling.is_file() {
        sibling
    } else {
        prepared
    }
}

fn main() {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let sibling_runtime = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("agent-studio-runtime{suffix}"));
    let prepared_runtime = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!(
            "agent-studio-runtime-{}{suffix}",
            env!("DESKTOP_TARGET")
        ));
    let runtime = select_runtime_path(sibling_runtime, prepared_runtime, cfg!(debug_assertions));
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = agent_studio_desktop::open(app, "rail");
        }))
        .plugin(agent_studio_desktop::init(agent_studio_desktop::Config {
            assets: String::new(),
            runtime,
            manage_autostart: true,
            default_enabled: true,
            show_rail: true,
        }))
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                let _ = app.set_dock_visibility(false);
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            let rail = MenuItem::with_id(app, "rail", "显示 / 隐藏会话栏", true, None::<&str>)?;
            let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
            // Updates belong to the standalone host, so they live on this tray menu
            // rather than in the shared plugin. The label tracks the native snapshot.
            let service = Arc::new(update_service::UpdateService::default());
            let update = MenuItem::with_id(
                app,
                "update",
                update_service::tray_label(&service.current()).0,
                true,
                None::<&str>,
            )?;
            app.manage(service);
            let update_item = update.clone();
            app.listen(update_service::STATE_EVENT, move |event| {
                let Ok(snapshot) = serde_json::from_str::<update_service::UpdateSnapshot>(event.payload()) else {
                    return;
                };
                let (label, enabled) = update_service::tray_label(&snapshot);
                let _ = update_item.set_text(label);
                let _ = update_item.set_enabled(enabled);
            });
            let quit = MenuItem::with_id(app, "quit", "退出 Perch", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&rail, &settings, &update, &quit])?;
            let preferences = agent_studio_desktop::rail_settings::stored_preferences(app.handle());
            let initial_tray_icon = preferences.tray_icon.clone();
            let tray_display = Arc::new(Mutex::new(TrayDisplay {
                icon: preferences.tray_icon,
                show_running: preferences.tray_show_running,
                show_done: preferences.tray_show_done,
                ..TrayDisplay::default()
            }));
            app.manage(tray_display.clone());
            TrayIconBuilder::with_id("agent-companion")
                .icon(icons::tray_icon_with_counts(
                    &initial_tray_icon,
                    0,
                    0,
                    preferences.tray_show_running,
                    preferences.tray_show_done,
                ))
                .icon_as_template(cfg!(target_os = "macos"))
                .tooltip("Perch · 栖伴")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "rail" => agent_studio_desktop::toggle_rail(app),
                    "settings" => {
                        let _ = agent_studio_desktop::open(app, "settings");
                    }
                    "update" => update_service::tray_activate(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            let settings_display = tray_display.clone();
            let settings_app = app.handle().clone();
            app.listen("agent-studio-rail-settings", move |event| {
                let Ok(preferences) = serde_json::from_str::<
                    agent_studio_desktop::rail_settings::Preferences,
                >(event.payload())
                else {
                    return;
                };
                update_tray_display(&settings_app, &settings_display, |display| {
                    display.icon = preferences.tray_icon;
                    display.show_running = preferences.tray_show_running;
                    display.show_done = preferences.tray_show_done;
                });
            });
            let state_display = tray_display.clone();
            let state_app = app.handle().clone();
            app.listen("monitor-state", move |event| {
                let Ok(snapshot) =
                    serde_json::from_str::<serde_json::Value>(event.payload())
                else {
                    return;
                };
                let (running, done) = tray_counts(&snapshot);
                update_tray_display(&state_app, &state_display, |display| {
                    display.running = running;
                    display.done = done;
                });
            });
            let connection_display = tray_display.clone();
            let connection_app = app.handle().clone();
            app.listen("monitor-connection", move |event| {
                if serde_json::from_str::<String>(event.payload())
                    .ok()
                    .as_deref()
                    != Some("offline")
                {
                    return;
                }
                update_tray_display(&connection_app, &connection_display, |display| {
                    display.running = 0;
                    display.done = 0;
                });
            });
            update_service::spawn_periodic_check(app.handle().clone());
            #[cfg(all(target_os = "macos", feature = "diagnostics"))]
            native_qa::schedule(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            update_service::update_config_get,
            update_service::update_config_set,
            update_service::update_state,
            update_service::update_check,
            update_service::update_download,
            update_service::update_install,
            update_service::update_open_release
        ])
        .build(tauri::generate_context!())
        .expect("Unable to start Perch")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested {
                api, code: None, ..
            } => api.prevent_exit(),
            // macOS 专属 variant，非 macOS 上不存在。
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                let _ = agent_studio_desktop::open(app, "rail");
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::{select_runtime_path, tray_counts};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn debug_prefers_prepared_runtime_and_release_prefers_sibling() {
        let dir = std::env::temp_dir().join(format!(
            "agent-companion-runtime-selection-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let sibling = dir.join("sibling");
        let prepared = dir.join("prepared");
        fs::write(&sibling, []).unwrap();
        fs::write(&prepared, []).unwrap();

        assert_eq!(
            select_runtime_path(sibling.clone(), prepared.clone(), true),
            prepared
        );
        assert_eq!(
            select_runtime_path(sibling.clone(), prepared.clone(), false),
            sibling
        );

        fs::remove_file(&prepared).unwrap();
        assert_eq!(
            select_runtime_path(sibling.clone(), prepared.clone(), true),
            sibling
        );
        fs::remove_file(&sibling).unwrap();
        assert_eq!(
            select_runtime_path(sibling, prepared.clone(), true),
            prepared
        );
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn tray_counts_include_waits_and_only_recent_completions() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let counts = tray_counts(&serde_json::json!({
            "sessions":[
                {"status":"running"},
                {"status":"wait"},
                {"status":"done","endedAt":now},
                {"status":"done","endedAt":now-31*60_000},
                {"status":"error","endedAt":now}
            ]
        }));
        assert_eq!(counts, (2, 1));
    }
}
