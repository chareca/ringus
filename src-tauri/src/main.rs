#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    env,
    process::ExitCode,
    sync::{Mutex, MutexGuard},
};

use ringus::{
    cli,
    jobs::Jobs,
    tools::{self, ErrorCode, Inspection, Job, Progress, Ring, TOOLS, Tool},
    windows::{Handoff, Screen, Windows, mini_position},
    worker,
};
use tauri::{
    AppHandle, Emitter, LogicalPosition, Manager, PhysicalPosition, Rect, RunEvent, State,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    ipc::{Channel, Response},
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    window::Color,
};

#[cfg(all(dev, not(debug_assertions)))]
compile_error!(
    "A release build needs `--features custom-protocol`. Without it, the app loads devUrl."
);

type Waiting = Mutex<Option<Handoff>>;

const BACKGROUND: Color = Color(0x0B, 0x09, 0x08, 0xFF);

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--worker") {
        worker::main();
        return ExitCode::SUCCESS;
    }
    // "--tray": start without a window, for example when the computer starts.
    let hidden = args.first().is_some_and(|arg| arg == "--tray");
    let jobs = match env::current_exe() {
        Ok(exe) => Jobs::new(exe),
        Err(_) => return ExitCode::FAILURE,
    };
    if !args.is_empty() && !hidden {
        return cli::main(args, &jobs);
    }

    let builder = tauri::Builder::default();
    // This must be the first plugin. The second process stops, and the first one shows its window.
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        in_background(app, |app| show_main(&app));
    }));
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(jobs)
        .manage(Waiting::default())
        .manage(Mutex::<Windows>::default())
        .invoke_handler(tauri::generate_handler![
            list_tools,
            inspect,
            run,
            cancel,
            page_count,
            preview,
            open_main,
            set_busy,
            take_handoff,
            next_tools,
            list_rings,
            save_ring,
            delete_ring
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            create_tray(app.handle())?;
            if !hidden {
                show_main(app.handle())?;
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if windows(window.app_handle()).close(window.label()) {
                    api.prevent_close();
                    let _ = window.hide();
                    leave_dock(window.app_handle(), window.label());
                }
            }
            WindowEvent::Destroyed => {
                windows(window.app_handle()).destroyed(window.label());
                leave_dock(window.app_handle(), window.label());
            }
            _ => {}
        })
        .build(tauri::generate_context!());
    let Ok(app) = app else {
        return ExitCode::FAILURE;
    };
    app.run(|app, event| match event {
        // Without a code, the last window closed. The app stays in the menu bar.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show_main(app);
        }
        RunEvent::Exit => app.state::<Jobs>().stop(),
        _ => {}
    });
    ExitCode::SUCCESS
}

fn windows(app: &AppHandle) -> MutexGuard<'_, Windows> {
    app.state::<Mutex<Windows>>().inner().lock().unwrap()
}

/// The Dock shows the icon only while the main window is open.
fn leave_dock(app: &AppHandle, label: &str) {
    #[cfg(target_os = "macos")]
    if label == "main" {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label);
}

fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
    let spanish = sys_locale::get_locale().is_some_and(|locale| locale.starts_with("es"));
    let (open, quit) = if spanish {
        ("Abrir Ringus", "Salir")
    } else {
        ("Open Ringus", "Quit")
    };
    let menu = Menu::with_items(app, &[&item("main", open)?])?;
    // Linux does not report a click on the icon.
    if cfg!(target_os = "linux") {
        menu.append(&item("mini", "Mini")?)?;
    }
    menu.append(&item("quit", quit)?)?;
    // macOS gives a template icon the color of the menu bar. The other systems show the color icon.
    let icon = if cfg!(target_os = "macos") {
        tauri::include_image!("icons/tray.png")
    } else {
        tauri::include_image!("icons/32x32.png")
    };
    TrayIconBuilder::new()
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Ringus")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "main" => in_background(app, |app| show_main(&app)),
            "mini" => in_background(app, |app| toggle_mini(&app, None)),
            _ => app.exit(0),
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                in_background(tray.app_handle(), move |app| toggle_mini(&app, Some(rect)));
            }
        })
        .build(app)?;
    Ok(())
}

/// On Windows, an event handler that creates a window blocks the app.
fn in_background(
    app: &AppHandle,
    work: impl FnOnce(AppHandle) -> tauri::Result<()> + Send + 'static,
) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || work(app));
}

fn toggle_mini(app: &AppHandle, icon: Option<Rect>) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("mini") {
        if windows(app).show("mini") {
            window.show()?;
            return window.set_focus();
        }
        let busy = windows(app).close("mini");
        return if busy {
            window.hide()
        } else {
            window.destroy()
        };
    }
    if windows(app).show("main") {
        return show_main(app);
    }
    let window = WebviewWindowBuilder::new(app, "mini", WebviewUrl::App("mini.html".into()))
        .title("Ringus")
        .inner_size(360.0, 440.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .background_color(BACKGROUND)
        .visible(false)
        .build()?;
    if let Some(icon) = icon {
        place_mini(app, &window, icon)?;
    }
    window.show()?;
    window.set_focus()
}

/// Puts the mini window at the icon. The rect of the icon is physical (tray-icon). macOS needs points: see mini_position.
fn place_mini(app: &AppHandle, window: &WebviewWindow, icon: Rect) -> tauri::Result<()> {
    let points = cfg!(target_os = "macos");
    let (position, size) = (
        icon.position.to_physical::<f64>(1.0),
        icon.size.to_physical::<f64>(1.0),
    );
    let icon = [position.x, position.y, size.width, size.height];
    // On macOS the cursor position is points multiplied by the scale of the primary screen.
    let cursor = app.cursor_position().map(|cursor| (cursor.x, cursor.y));
    let mut pointer = cursor.unwrap_or((icon[0] + icon[2] / 2.0, icon[1] + icon[3] / 2.0));
    if points {
        let scale = app
            .primary_monitor()?
            .map_or(1.0, |monitor| monitor.scale_factor());
        pointer = (pointer.0 / scale, pointer.1 / scale);
    }
    let screens: Vec<_> = app
        .available_monitors()?
        .iter()
        .map(|monitor| {
            let (position, size, work) = (monitor.position(), monitor.size(), monitor.work_area());
            Screen {
                monitor: [
                    position.x.into(),
                    position.y.into(),
                    size.width.into(),
                    size.height.into(),
                ],
                work: [
                    work.position.x.into(),
                    work.position.y.into(),
                    work.size.width.into(),
                    work.size.height.into(),
                ],
                scale: monitor.scale_factor(),
            }
        })
        .collect();
    let place = mini_position(icon, pointer, &screens, (360.0, 440.0), points);
    match place {
        Some((x, y)) if points => window.set_position(LogicalPosition::new(x, y)),
        Some((x, y)) => window.set_position(PhysicalPosition::new(x, y)),
        // The user has not confirmed the position on all the systems yet. Without a position, the log shows why.
        None => {
            let screens: Vec<_> = screens
                .iter()
                .map(|screen| [&screen.monitor[..], &screen.work[..], &[screen.scale]].concat())
                .collect();
            let details = serde_json::json!({
                "icon": icon,
                "pointer": [pointer.0, pointer.1],
                "screens": screens,
                "points": points,
            });
            app.state::<Jobs>().log_details("mini_position", details);
            Ok(())
        }
    }
}

fn show_main(app: &AppHandle) -> tauri::Result<()> {
    windows(app).show("main");
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Regular)?;
    let window = match app.get_webview_window("main") {
        Some(window) => window,
        None => {
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Ringus")
                    .inner_size(1100.0, 720.0)
                    .min_inner_size(360.0, 480.0)
                    .background_color(BACKGROUND);
            // No title bar: the three buttons are above the content, in the row of the search (style.css).
            #[cfg(target_os = "macos")]
            let window = window
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                .traffic_light_position(tauri::LogicalPosition::new(16.0, 32.0));
            window.build()?
        }
    };
    window.unminimize()?;
    window.show()?;
    window.set_focus()
}

/// The jobs wait for a worker process, so they do not run on the threads of the async runtime.
async fn blocking<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&Jobs) -> Result<T, ErrorCode> + Send + 'static,
) -> Result<T, ErrorCode> {
    let result = tauri::async_runtime::spawn_blocking(move || work(&app.state::<Jobs>())).await;
    result.unwrap_or(Err(ErrorCode::Internal))
}

#[tauri::command]
fn list_tools() -> &'static [Tool] {
    TOOLS
}

#[tauri::command]
async fn inspect(app: AppHandle, paths: Vec<String>) -> Result<Inspection, ErrorCode> {
    blocking(app, |jobs| jobs.inspect(paths)).await
}

#[tauri::command]
async fn run(
    app: AppHandle,
    job: Job,
    progress: Channel<Progress>,
) -> Result<Vec<std::path::PathBuf>, ErrorCode> {
    blocking(app, move |jobs| {
        jobs.run(job, |step| {
            let _ = progress.send(step);
        })
    })
    .await
}

#[tauri::command]
fn cancel(jobs: State<Jobs>, id: String) {
    jobs.cancel(&id);
}

#[tauri::command]
async fn page_count(
    app: AppHandle,
    path: String,
    password: Option<String>,
) -> Result<usize, ErrorCode> {
    blocking(app, |jobs| jobs.page_count(path, password)).await
}

#[tauri::command]
async fn preview(
    app: AppHandle,
    path: String,
    page: usize,
    password: Option<String>,
) -> Result<Response, ErrorCode> {
    blocking(app, move |jobs| jobs.preview(path, page, password))
        .await
        .map(Response::new)
}

#[tauri::command]
async fn open_main(app: AppHandle, handoff: Handoff) -> Result<(), ErrorCode> {
    if handoff
        .tool
        .as_ref()
        .is_some_and(|tool| tools::find(tool).is_none())
    {
        return Err(ErrorCode::InvalidOption);
    }
    if let Some(ring) = handoff.ring.clone() {
        let rings = blocking(app.clone(), |jobs| jobs.list_rings()).await?;
        if handoff.tool.is_some() || !rings.iter().any(|saved| saved.id == ring) {
            return Err(ErrorCode::InvalidOption);
        }
    }
    {
        let waiting = app.state::<Waiting>();
        let mut waiting = waiting.lock().unwrap();
        *waiting = Some(Handoff::join(waiting.take(), handoff));
    }
    show_main(&app)
        .and_then(|()| app.emit_to("main", "handoff", ()))
        .map_err(|_| ErrorCode::Internal)
}

#[tauri::command]
async fn set_busy(window: WebviewWindow, busy: bool, failed: bool) -> Result<(), ErrorCode> {
    let finished = windows(window.app_handle()).set_busy(window.label(), busy, failed);
    if finished {
        window.destroy().map_err(|_| ErrorCode::Internal)?;
    }
    Ok(())
}

#[tauri::command]
fn take_handoff(waiting: State<Waiting>) -> Option<Handoff> {
    waiting.lock().unwrap().take()
}

#[tauri::command]
async fn next_tools(
    app: AppHandle,
    paths: Vec<String>,
    steps: Vec<String>,
) -> Result<Vec<&'static str>, ErrorCode> {
    blocking(app, |jobs| jobs.next_tools(paths, steps)).await
}

#[tauri::command]
async fn list_rings(app: AppHandle) -> Result<Vec<Ring>, ErrorCode> {
    blocking(app, |jobs| jobs.list_rings()).await
}

#[tauri::command]
async fn save_ring(app: AppHandle, ring: Ring) -> Result<Ring, ErrorCode> {
    blocking(app, |jobs| jobs.save_ring(ring)).await
}

#[tauri::command]
async fn delete_ring(app: AppHandle, id: String) -> Result<(), ErrorCode> {
    blocking(app, move |jobs| jobs.delete_ring(&id)).await
}
