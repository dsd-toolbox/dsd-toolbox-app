// DSD Toolbox desktop app. GPL-3.0-or-later. A thin shell over dsd-toolbox-core.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use dsd_toolbox_core::{Core, DiscInfo, Event, Job, JobId, JobResult, JobSpec, MeasureStatus, Ps3Status};
use serde::Serialize;
use std::path::PathBuf;
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{Emitter, Manager, State};

struct App {
    core: Core,
}

#[derive(Serialize)]
struct Snapshot {
    jobs: Vec<Job>,
    results: Vec<JobResult>,
}

#[tauri::command]
fn file_size(path: String) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    // Reveal an entry inside the folder, so the file manager opens the folder itself (revealing the folder would
    // open its parent). On Linux the opener plugin asks the file manager over D-Bus and falls back to the
    // OpenURI portal, so this works inside Flatpak without xdg-open.
    let dir = PathBuf::from(&path);
    let target = std::fs::read_dir(&dir)
        .ok()
        .and_then(|mut d| d.find_map(|e| e.ok().map(|e| e.path())))
        .unwrap_or(dir);
    tauri_plugin_opener::reveal_item_in_dir(target).map_err(|e| e.to_string())
}

#[tauri::command]
fn demo_files() -> Vec<String> {
    // Screenshot/test helper: DSDTB_DEMO is a path-separated list of files to preload.
    std::env::var("DSDTB_DEMO")
        .map(|v| std::env::split_paths(&v).map(|p| p.to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

#[tauri::command]
fn default_output() -> String {
    dsd_toolbox_core::default_output_dir().to_string_lossy().into_owned()
}

#[tauri::command]
fn snapshot(app: State<App>) -> Snapshot {
    Snapshot {
        jobs: app.core.jobs(),
        results: app.core.results(),
    }
}

#[tauri::command]
fn submit(app: State<App>, spec: JobSpec) -> JobId {
    app.core.submit(spec)
}

#[tauri::command]
fn cancel(app: State<App>, id: JobId) {
    app.core.cancel(id)
}

#[tauri::command]
fn cancel_all(app: State<App>) {
    app.core.cancel_all()
}

#[tauri::command]
fn remove_job(app: State<App>, id: JobId) {
    app.core.remove(id)
}

#[tauri::command]
fn retry(app: State<App>, id: JobId) -> Option<JobId> {
    app.core.retry(id)
}

#[tauri::command]
fn probe_iso(app: State<App>, path: String) -> Result<DiscInfo, String> {
    app.core.probe_iso(&PathBuf::from(path))
}

#[tauri::command]
fn ps3_status(app: State<App>, host: String, port: u16) -> Ps3Status {
    app.core.ps3_status(&host, port)
}

#[tauri::command]
async fn probe_ps3(app: State<'_, App>, host: String, port: u16) -> Result<DiscInfo, String> {
    let core = app.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.probe_ps3(&host, port))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn measure_status(app: State<App>) -> MeasureStatus {
    app.core.measure_status()
}

/// WebKitGTK's DMABUF renderer gives a blank or broken window on the proprietary NVIDIA driver (seen on Wayland and
/// X11 alike). Tauri and wry do not guard against it, so turn the renderer off when an NVIDIA kernel module is
/// loaded, before the web view starts. An explicit setting by the user wins.
#[cfg(target_os = "linux")]
fn nvidia_dmabuf_guard() {
    let nvidia = std::path::Path::new("/proc/driver/nvidia").exists() || std::path::Path::new("/sys/module/nvidia").exists();
    if nvidia && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: called first thing in main, before any other thread exists.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    nvidia_dmabuf_guard();
    let (core, rx) = Core::new();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App { core })
        .invoke_handler(tauri::generate_handler![
            file_size,
            open_folder,
            default_output,
            demo_files,
            snapshot,
            submit,
            cancel,
            cancel_all,
            remove_job,
            retry,
            probe_iso,
            ps3_status,
            measure_status
        ])
        .setup(move |app| {
            let add = MenuItemBuilder::with_id("add", "Add files…")
                .accelerator("CmdOrCtrl+O")
                .build(app)?;
            let out = MenuItemBuilder::with_id("out", "Choose output folder…")
                .accelerator("CmdOrCtrl+Shift+O")
                .build(app)?;
            let about = MenuItemBuilder::with_id("about", "About DSD Toolbox").build(app)?;
            let file = SubmenuBuilder::new(app, "File").item(&add).item(&out).separator().quit().build()?;
            let help = SubmenuBuilder::new(app, "Help").item(&about).build()?;
            let menu = MenuBuilder::new(app).items(&[&file, &help]).build()?;
            app.set_menu(menu)?;
            // Forward core events to the web view.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for ev in rx {
                    let name = match &ev {
                        Event::Job(_) => "job",
                        Event::Result(_) => "result",
                        Event::Removed(_) => "removed",
                    };
                    let _ = handle.emit(name, ev);
                }
            });
            Ok(())
        })
        .on_menu_event(|app, ev| {
            let id = ev.id().as_ref().to_string();
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.emit("menu", id);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running DSD Toolbox");
}
