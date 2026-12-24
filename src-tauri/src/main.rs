#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod model;
mod state;
mod updater;
mod windows;

use model::{Mode, Result, err};
use serde_json::{Value, json};
use state::{Change, Core, Shared};
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use tauri::{
    AppHandle, Manager, State,
    menu::{CheckMenuItem, Menu, MenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

async fn worker<T: Send + 'static>(task: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(err)?
}

#[tauri::command]
async fn snapshot(state: State<'_, Shared>, logs: bool) -> Result<Value> {
    let state = state.inner().clone();
    worker(move || Ok(state.lock().map_err(err)?.view(logs))).await
}

fn execute(app: &AppHandle, change: Change) -> Result<usize> {
    let result = state::change(app.state::<Shared>().inner(), change);
    if let Err(e) = refresh_tray(app) {
        app.state::<Shared>().lock().unwrap().report(e)
    }
    result
}

#[tauri::command]
async fn update(app: AppHandle, change: Change) -> Result<usize> {
    worker(move || execute(&app, change)).await
}

#[tauri::command]
async fn url_test(state: State<'_, Shared>, ids: Vec<String>) -> Result<()> {
    let state = state.inner().clone();
    worker(move || state::test_nodes(&state, ids)).await
}

#[tauri::command]
async fn processes() -> Result<Vec<Value>> {
    worker(|| {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        let mut list: Vec<_> = system
            .processes()
            .values()
            .filter_map(|p| {
                let name = p.name().to_string_lossy().into_owned();
                if !name.to_ascii_lowercase().ends_with(".exe") {
                    return None;
                }
                Some((name, p.exe().map(|p| p.to_string_lossy().into_owned())))
            })
            .collect();
        list.sort_by_cached_key(|(n, p)| (n.to_lowercase(), p.clone()));
        list.dedup();
        Ok(list
            .into_iter()
            .map(|(name, path)| json!({"name":name,"path":path}))
            .collect())
    })
    .await
}

#[tauri::command]
async fn browse_exe() -> Result<Option<String>> {
    worker(|| {
        Ok(rfd::FileDialog::new()
            .add_filter("Программы Windows", &["exe"])
            .pick_file()
            .map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

fn show(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn refresh_tray(app: &AppHandle) -> Result<()> {
    let (mode, nodes) = {
        let state = app.state::<Shared>();
        let core = state.lock().map_err(err)?;
        (
            core.mode(),
            core.data
                .nodes
                .iter()
                .map(|n| {
                    (
                        n.id.clone(),
                        format!("{:?} · {}", n.group, n.name.replace('&', "&&")),
                        Some(&n.id) == core.data.selected.as_ref(),
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let Some(tray) = app.tray_by_id("rustbox") else {
        return Err("Трей недоступен".into());
    };
    let menu = Menu::new(app).map_err(err)?;
    menu.append(
        &MenuItem::with_id(app, "show", "Открыть RustBox", true, None::<&str>).map_err(err)?,
    )
    .map_err(err)?;
    for item in [Mode::Off, Mode::Proxy, Mode::TUN] {
        let label = format!("{item:?}");
        menu.append(
            &CheckMenuItem::with_id(
                app,
                &label,
                &label,
                item == Mode::Off || !nodes.is_empty(),
                item == mode,
                None::<&str>,
            )
            .map_err(err)?,
        )
        .map_err(err)?;
    }
    let sub = Submenu::new(app, "Активный узел", !nodes.is_empty()).map_err(err)?;
    for (id, name, selected) in nodes {
        sub.append(
            &CheckMenuItem::with_id(app, id, name, true, selected, None::<&str>).map_err(err)?,
        )
        .map_err(err)?;
    }
    menu.append(&sub).map_err(err)?;
    menu.append(&MenuItem::with_id(app, "quit", "Выход", true, None::<&str>).map_err(err)?)
        .map_err(err)?;
    tray.set_menu(Some(menu)).map_err(err)?;
    tray.set_tooltip(Some(format!("RustBox · {mode:?}")))
        .map_err(err)
}

fn main() {
    updater::finish_restart();
    if std::env::args_os().any(|a| a == "--reset-proxy") {
        if let Err(e) = windows::set_proxy(None) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            snapshot,
            update,
            url_test,
            processes,
            browse_exe,
            updater::install_update
        ])
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                windows::caption(window.hwnd()?.0);
            }
            let core =
                Core::open(app.path().app_local_data_dir()?).map_err(std::io::Error::other)?;
            let shared = Arc::new(Mutex::new(core));
            app.manage(shared.clone());
            TrayIconBuilder::with_id("rustbox")
                .icon(app.default_window_icon().unwrap().clone())
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show(tray.app_handle())
                    }
                })
                .on_menu_event(|app, event| {
                    let change = match event.id.as_ref() {
                        "show" => return show(app),
                        "quit" => return app.exit(0),
                        "Off" => Change::Mode { mode: Mode::Off },
                        "Proxy" => Change::Mode { mode: Mode::Proxy },
                        "TUN" => Change::Mode { mode: Mode::TUN },
                        id => Change::Select { id: id.to_owned() },
                    };
                    let app = app.clone();
                    thread::spawn(move || {
                        if execute(&app, change).is_err() {
                            show(&app)
                        }
                    });
                })
                .build(app)?;
            refresh_tray(app.handle()).map_err(std::io::Error::other)?;
            let handle = app.handle().clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let changed = {
                        let mut core = shared.lock().unwrap();
                        let mode = core.mode();
                        core.tick();
                        core.mode() != mode
                    };
                    if changed {
                        let _ = refresh_tray(&handle);
                    }
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("RustBox failed to start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(state) = app.try_state::<Shared>()
                && let Err(e) = state.lock().unwrap().shutdown()
            {
                eprintln!("{e}")
            }
        });
}
