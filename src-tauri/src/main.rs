#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod guard;
mod live;
mod model;
mod network;
mod preferences;
mod recovery;
mod routing;
mod state;
mod updater;
mod windows;

use model::{Mode, Result, err};
use serde_json::{Value, json};
use state::{Change, Core, Shared};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Manager, State, WebviewWindowBuilder, WindowEvent,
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
    let update_caption = matches!(change, Change::Theme { .. });
    let lightweight = match &change {
        Change::Lightweight { enabled } => Some(*enabled),
        _ => None,
    };
    let result = state::change(app.state::<Shared>().inner(), change);
    if result.is_ok()
        && update_caption
        && let Some(win) = app.get_webview_window("main")
    {
        apply_caption(&win).map_err(err)?;
    }
    if result.is_ok()
        && let Some(enabled) = lightweight
    {
        app.state::<TrayWindow>()
            .enabled
            .store(enabled, Ordering::Release);
    }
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

#[derive(Default)]
struct TrayWindow {
    enabled: AtomicBool,
    unloading: AtomicBool,
    opening: Mutex<()>,
}

fn apply_caption(win: &tauri::WebviewWindow) -> tauri::Result<()> {
    let theme = win
        .try_state::<Shared>()
        .map(|state| state.lock().unwrap().data.theme)
        .unwrap_or_default();
    windows::caption(win.hwnd()?.0, theme);
    Ok(())
}

fn restore(app: &AppHandle) -> tauri::Result<()> {
    let state = app.state::<TrayWindow>();
    let _guard = state.opening.lock().unwrap();
    let win = match app.get_webview_window("main") {
        Some(win) => win,
        None => {
            let win =
                WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?.build()?;
            apply_caption(&win)?;
            win
        }
    };
    win.show()?;
    win.unminimize()?;
    win.set_focus()
}

fn show(app: &AppHandle) {
    // Building WebView2 synchronously in a Windows menu callback can deadlock.
    let app = app.clone();
    thread::spawn(move || {
        if let Err(e) = restore(&app) {
            app.state::<Shared>().lock().unwrap().report(err(&e));
            rfd::MessageDialog::new()
                .set_title("RustBox")
                .set_description(err(e))
                .show();
        }
    });
}

fn send_to_tray(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let state = window.state::<TrayWindow>();
    if !state.enabled.load(Ordering::Acquire) {
        return window.hide();
    }
    state.unloading.store(true, Ordering::Release);
    window
        .destroy()
        .inspect_err(|_| state.unloading.store(false, Ordering::Release))
}

fn close_request(window: &tauri::Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != "main" {
        return;
    }
    api.prevent_close();
    let choice = rfd::MessageDialog::new()
        .set_parent(window)
        .set_title("RustBox")
        .set_description(
            "При закрытии RustBox отключит VPN и снимет блокировку сети. Если свернуть в трей, подключение сохранится.",
        )
        .set_buttons(rfd::MessageButtons::YesNoCancelCustom(
            "Свернуть в трей".into(),
            "Закрыть RustBox".into(),
            "Отмена".into(),
        ))
        .show();
    use rfd::MessageDialogResult::*;
    match choice {
        Custom(label) if label == "Закрыть RustBox" => window.app_handle().exit(0),
        Custom(label) if label == "Свернуть в трей" => {
            if let Some(main) = window.get_webview_window("main")
                && let Err(e) = send_to_tray(&main)
            {
                window.state::<Shared>().lock().unwrap().report(err(e));
            }
        }
        _ => {}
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
                        n.favorite,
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
    let favorites = Submenu::new(app, "Избранное", nodes.iter().any(|n| n.3)).map_err(err)?;
    let sub = Submenu::new(app, "Все узлы", !nodes.is_empty()).map_err(err)?;
    for (id, name, selected, favorite) in nodes {
        if favorite {
            favorites
                .append(
                    &CheckMenuItem::with_id(
                        app,
                        format!("favorite-{id}"),
                        &name,
                        true,
                        selected,
                        None::<&str>,
                    )
                    .map_err(err)?,
                )
                .map_err(err)?;
        }
        sub.append(
            &CheckMenuItem::with_id(app, id, name, true, selected, None::<&str>).map_err(err)?,
        )
        .map_err(err)?;
    }
    menu.append(&favorites).map_err(err)?;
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
        .on_window_event(close_request)
        .invoke_handler(tauri::generate_handler![
            snapshot,
            update,
            url_test,
            processes,
            browse_exe,
            state::tools::speed_test,
            state::tools::diagnose,
            updater::install_update
        ])
        .setup(|app| {
            let core =
                Core::open(app.path().app_local_data_dir()?).map_err(std::io::Error::other)?;
            app.manage(TrayWindow {
                enabled: AtomicBool::new(core.data.lightweight),
                ..Default::default()
            });
            let shared = Arc::new(Mutex::new(core));
            app.manage(shared.clone());
            if let Some(window) = app.get_webview_window("main") {
                apply_caption(&window)?;
            }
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
                        id => Change::Select {
                            id: id.strip_prefix("favorite-").unwrap_or(id).to_owned(),
                        },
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
            let manager = app.handle().clone();
            thread::spawn(move || {
                loop {
                    let state = manager.state::<Shared>();
                    match state::subscriptions::refresh_due(&state) {
                        Ok(true) => {
                            let _ = refresh_tray(&manager);
                        }
                        Ok(false) => {}
                        Err(e) => state.lock().unwrap().report(e),
                    }
                    thread::sleep(Duration::from_secs(60));
                }
            });
            let watcher = app.handle().clone();
            thread::spawn(move || {
                loop {
                    let state = watcher.state::<Shared>();
                    match state::observe_network(&state) {
                        Ok(true) => {
                            let _ = refresh_tray(&watcher);
                        }
                        Ok(false) => {}
                        Err(e) => state.lock().unwrap().report(e),
                    }
                    thread::sleep(Duration::from_secs(5));
                }
            });
            let sites = shared.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(300));
                    state::refresh_sites(&sites);
                }
            });
            let diagnostics = shared.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(60));
                    state::tools::check_connection(&diagnostics);
                }
            });
            let monitor = app.handle().clone();
            thread::spawn(move || {
                let interval = Duration::from_secs(15);
                let mut next = Instant::now() + interval;
                loop {
                    thread::sleep(next.saturating_duration_since(Instant::now()));
                    next = Instant::now() + interval;
                    let state = monitor.state::<Shared>();
                    match state::check_health(&state) {
                        Ok(true) => {
                            let _ = refresh_tray(&monitor);
                        }
                        Ok(false) => {}
                        Err(e) => state.lock().unwrap().log_failover_error(e),
                    }
                }
            });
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
        .run(handle_event);
}

fn handle_event(app: &AppHandle, event: tauri::RunEvent) {
    if let tauri::RunEvent::ExitRequested {
        code: None,
        ref api,
        ..
    } = event
        && app
            .state::<TrayWindow>()
            .unloading
            .swap(false, Ordering::AcqRel)
    {
        api.prevent_exit();
    }
    if let tauri::RunEvent::Exit = event
        && let Some(state) = app.try_state::<Shared>()
        && let Err(e) = state.lock().unwrap().shutdown()
    {
        eprintln!("{e}")
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop with WebView2"]
fn unload_and_restore_webview() {
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "app.rustbox.window-test".into();
    context.config_mut().app.windows[0].title = "RustBox · WebView2 test".into();
    let app = tauri::Builder::default()
        .any_thread()
        .manage(TrayWindow {
            enabled: AtomicBool::new(true),
            ..Default::default()
        })
        .on_window_event(close_request)
        .build(context)
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let handle = app.handle().clone();
    let exit = app.run_return(move |app, event| {
        if matches!(event, tauri::RunEvent::Ready) {
            let handle = handle.clone();
            let send = send.clone();
            thread::spawn(move || {
                let result = (|| -> Result<()> {
                    for _ in 0..2 {
                        handle
                            .get_webview_window("main")
                            .ok_or("missing window")?
                            .minimize()
                            .map_err(err)?;
                        let window = handle
                            .get_webview_window("main")
                            .ok_or("minimize destroyed window")?;
                        if !window.is_visible().map_err(err)? {
                            return Err("minimize hid window".into());
                        }
                        restore(&handle).map_err(err)?;
                        use windows_sys::Win32::UI::{
                            Controls::TDM_CLICK_BUTTON, WindowsAndMessaging::*,
                        };
                        let hwnd = window.hwnd().map_err(err)?.0;
                        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                        let start = Instant::now();
                        loop {
                            // Exercise the actual native task dialog owned by this test window.
                            let popup = unsafe { GetLastActivePopup(hwnd) };
                            if !popup.is_null()
                                && popup != hwnd
                                && unsafe { GetWindow(popup, GW_OWNER) } == hwnd
                                && unsafe { IsWindowVisible(popup) } != 0
                            {
                                // rfd's first custom button is ID_CUSTOM_YES.
                                unsafe { PostMessageW(popup, TDM_CLICK_BUTTON as u32, 1004, 0) };
                                break;
                            }
                            if start.elapsed() > Duration::from_secs(5) {
                                return Err("missing close dialog".into());
                            }
                            thread::sleep(Duration::from_millis(20));
                        }
                        let start = Instant::now();
                        while handle.get_webview_window("main").is_some()
                            || handle
                                .state::<TrayWindow>()
                                .unloading
                                .load(Ordering::Acquire)
                        {
                            if start.elapsed() > Duration::from_secs(5) {
                                return Err("webview remained loaded".into());
                            }
                            thread::sleep(Duration::from_millis(20));
                        }
                        restore(&handle).map_err(err)?;
                    }
                    Ok(())
                })();
                send.send(result).unwrap();
                handle.exit(0);
            });
        }
        handle_event(app, event);
    });
    assert_eq!(exit, 0);
    receive.try_recv().unwrap().unwrap();
}
