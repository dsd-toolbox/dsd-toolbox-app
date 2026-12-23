// DSD Toolbox desktop app. GPL-3.0-or-later. A thin shell over dsd-toolbox-core.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use dsd_toolbox_core::{Core, DiscInfo, Event, ExistingCheck, Job, JobId, JobResult, JobSpec, MeasureStatus, Ps3Status};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{Emitter, Manager, State};

struct App {
    core: Core,
    /// A file named on the command line, until the web view has asked for it.
    open: Mutex<Option<String>>,
}

/// The file a command line names: the first argument that is not an option, as a path (a `file://` URI is
/// accepted, as some launchers pass one).
fn file_arg(args: &[String]) -> Option<String> {
    let a = args.iter().skip(1).find(|a| !a.starts_with('-'))?;
    let a = a
        .strip_prefix("file://")
        .map(|p| p.replace("%20", " "))
        .unwrap_or_else(|| a.clone());
    (!a.is_empty()).then_some(a)
}

#[tauri::command]
fn take_open_file(app: State<App>) -> Option<String> {
    app.open.lock().ok().and_then(|mut o| o.take())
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
    // The file manager selects the file; if it can't be asked (no FileManager1 service, or a sandbox
    // without that permission), open the folder itself through xdg-open, which Flatpak sends to the portal.
    tauri_plugin_opener::reveal_item_in_dir(&target)
        .or_else(|_| tauri_plugin_opener::open_path(folder_of(&target), None::<&str>))
        .map_err(|e| e.to_string())
}

fn folder_of(p: &std::path::Path) -> String {
    let d = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
    d.to_string_lossy().into_owned()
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
fn lookup_iso(app: State<App>, path: String) {
    app.core.lookup_iso(&PathBuf::from(path));
}

#[tauri::command]
fn lookup_ps3(app: State<App>, host: String, port: u16) {
    app.core.lookup_ps3(&host, port);
}

#[tauri::command]
fn lookup_cancel(app: State<App>, key: String) {
    app.core.lookup_cancel(&key);
}

#[tauri::command]
async fn check_existing(app: State<'_, App>, specs: Vec<JobSpec>) -> Result<ExistingCheck, String> {
    let core = app.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.check_existing(&specs))
        .await
        .map_err(|e| e.to_string())?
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

// ---- minimum window size: 960x640 times the system text scale
// The window is resizable and remembers its size. Content never changes it (lists scroll). The one time the app
// resizes it is when a larger text size raises the minimum above the current size.
const MIN: (f64, f64) = (960.0, 640.0);

/// The system text scale: GNOME and KDE through the settings portal (works inside Flatpak), Windows from "Make
/// text bigger", 1 elsewhere.
fn text_scale() -> f64 {
    let f = {
        #[cfg(target_os = "linux")]
        {
            std::process::Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    "org.freedesktop.portal.Desktop",
                    "--object-path",
                    "/org/freedesktop/portal/desktop",
                    "--method",
                    "org.freedesktop.portal.Settings.Read",
                    "org.gnome.desktop.interface",
                    "text-scaling-factor",
                ])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|t| parse_scale(&t))
        }
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("reg")
                .args(["query", r"HKCU\Software\Microsoft\Accessibility", "/v", "TextScaleFactor"])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|t| {
                    t.split_whitespace()
                        .last()
                        .and_then(|v| v.trim_start_matches("0x").parse::<f64>().ok())
                })
                .map(|p| p / 100.0)
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            None::<f64>
        }
    };
    f.filter(|f| f.is_finite()).unwrap_or(1.0).clamp(1.0, 3.0)
}

/// The number in a portal answer such as `(<<1.25>>,)`.
#[cfg(any(target_os = "linux", test))]
fn parse_scale(answer: &str) -> Option<f64> {
    let t: String = answer.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    t.parse().ok()
}

/// The minimum size for a text factor, cut to the work area (logical pixels).
fn min_size(factor: f64, avail: Option<(f64, f64)>) -> (f64, f64) {
    let (mut w, mut h) = ((MIN.0 * factor).round(), (MIN.1 * factor).round());
    if let Some((aw, ah)) = avail {
        w = w.min(aw);
        h = h.min(ah);
    }
    (w, h)
}

fn apply_min_size(app: &tauri::AppHandle, factor: f64) {
    use tauri::LogicalSize;
    let Some(w) = app.get_webview_window("main") else { return };
    let scale = w.scale_factor().unwrap_or(1.0);
    let avail = w.current_monitor().ok().flatten().map(|m| {
        let r = m.work_area();
        (f64::from(r.size.width) / scale, f64::from(r.size.height) / scale)
    });
    let (mw, mh) = min_size(factor, avail);
    let _ = w.set_min_size(Some(LogicalSize::new(mw, mh)));
    // only a raised minimum moves the size
    if let Ok(cur) = w.inner_size() {
        let (cw, ch) = (f64::from(cur.width) / scale, f64::from(cur.height) / scale);
        if cw < mw || ch < mh {
            let _ = w.set_size(LogicalSize::new(cw.max(mw), ch.max(mh)));
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    nvidia_dmabuf_guard();
    let (core, rx) = Core::new();
    let open = file_arg(&std::env::args().collect::<Vec<_>>());
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
                if let Some(f) = file_arg(&args) {
                    let _ = w.emit("open-file", f);
                }
            }
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::SIZE | tauri_plugin_window_state::StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App {
            core,
            open: Mutex::new(open),
        })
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
            probe_ps3,
            take_open_file,
            lookup_iso,
            lookup_ps3,
            lookup_cancel,
            check_existing,
            ps3_status,
            measure_status
        ])
        .setup(move |app| {
            // The File menu is only a set of shortcuts (the pages have their own buttons): macOS expects a menu,
            // everywhere else the web view handles Ctrl+O and Ctrl+Shift+O and About sits in the sidebar.
            #[cfg(target_os = "macos")]
            {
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
            }
            // Set the minimum size for the text size now, and again whenever the setting changes.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut last = 0.0;
                loop {
                    let f = text_scale();
                    if (f - last).abs() > f64::EPSILON {
                        last = f;
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || apply_min_size(&h, f));
                    }
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            });
            // Forward core events to the web view.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for ev in rx {
                    let name = match &ev {
                        Event::Job(_) => "job",
                        Event::Result(_) => "result",
                        Event::Removed(_) => "removed",
                        Event::Lookup(_) => "lookup",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_a_policy_that_stops_inline_script() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = conf["app"]["security"]["csp"].as_str().expect("a content security policy is set");
        let directives: Vec<&str> = csp.split(';').map(str::trim).collect();
        assert!(directives.contains(&"default-src 'self'"));
        // Without a script-src of its own, script falls back to default-src: only the app's own files run.
        assert!(!csp.contains("script-src") && !csp.contains("unsafe-eval"));
    }

    #[test]
    fn the_portal_answer_is_read() {
        assert_eq!(parse_scale("(<<1.25>>,)\n"), Some(1.25));
        assert_eq!(parse_scale("(<<1.0>>,)"), Some(1.0));
        assert_eq!(parse_scale("Error"), None);
    }

    #[test]
    fn the_minimum_size_follows_the_text_factor() {
        assert_eq!(min_size(1.0, None), (960.0, 640.0));
        assert_eq!(min_size(1.25, None), (1200.0, 800.0));
        assert_eq!(min_size(1.5, None), (1440.0, 960.0));
    }

    #[test]
    fn the_minimum_never_exceeds_the_work_area() {
        assert_eq!(min_size(1.5, Some((1366.0, 728.0))), (1366.0, 728.0));
    }
}
