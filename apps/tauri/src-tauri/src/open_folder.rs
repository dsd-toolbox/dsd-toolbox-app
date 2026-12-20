// Opens a folder in the system file manager. On Linux, never calls FileManager1 / ShowItems /
// reveal_item_in_dir (current Nautilus segfaults on ShowItems from a Flatpak sandbox, and the
// portal's OpenDirectory delegates to ShowItems and targets the parent folder). macOS and Windows
// keep their native item reveal.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxOpenMethod {
    PortalOpenFile,
    XdgOpen,
}

#[cfg(any(target_os = "linux", test))]
pub fn choose_linux_methods(sandboxed: bool) -> &'static [LinuxOpenMethod] {
    if sandboxed {
        &[LinuxOpenMethod::PortalOpenFile, LinuxOpenMethod::XdgOpen]
    } else {
        &[LinuxOpenMethod::XdgOpen, LinuxOpenMethod::PortalOpenFile]
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_flatpak_with<F, E>(path_exists: F, env_var: E) -> bool
where
    F: Fn(&std::path::Path) -> bool,
    E: Fn(&str) -> Option<std::ffi::OsString>,
{
    path_exists(std::path::Path::new("/.flatpak-info")) || env_var("FLATPAK_ID").is_some_and(|v| !v.is_empty())
}

#[cfg(any(target_os = "linux", test))]
fn portal_request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

#[cfg(any(target_os = "linux", test))]
fn option_safe_arg(path: &std::path::Path) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStrExt;
    let raw = path.as_os_str();
    if raw.as_bytes().first() == Some(&b'-') {
        let mut safe = std::ffi::OsString::from("./");
        safe.push(raw);
        safe
    } else {
        raw.to_os_string()
    }
}

#[cfg(any(target_os = "linux", test))]
fn open_with_methods<F>(dir: &std::path::Path, methods: &[LinuxOpenMethod], mut run: F) -> Result<(), String>
where
    F: FnMut(LinuxOpenMethod, &std::path::Path) -> Result<(), String>,
{
    let mut errors = Vec::new();
    for &method in methods {
        match run(method, dir) {
            Ok(()) => return Ok(()),
            Err(e) => errors.push(format!("{method:?}: {e}")),
        }
    }
    if errors.is_empty() {
        Err(format!("No method available to open {}", dir.display()))
    } else {
        Err(errors.join("; "))
    }
}

pub fn open_folder(path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("No folder path provided".into());
    }
    platform::open_folder(std::path::Path::new(path))
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::collections::HashMap;
    use std::os::fd::OwnedFd;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

    pub fn open_folder(dir: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(dir).map_err(|e| format!("Folder is not accessible: {e}"))?;
        if !meta.is_dir() {
            return Err("Path is not a folder".into());
        }
        let sandboxed = is_flatpak_with(Path::exists, |k| std::env::var_os(k));
        let methods = choose_linux_methods(sandboxed);
        open_with_methods(dir, methods, |method, d| match method {
            LinuxOpenMethod::PortalOpenFile => open_with_portal(d),
            LinuxOpenMethod::XdgOpen => open_with_xdg_open(d),
        })
    }

    fn next_handle_token() -> String {
        let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("dsdtb_{}_{}", std::process::id(), seq)
    }

    fn open_with_portal(dir: &Path) -> Result<(), String> {
        // Open the folder descriptor first and verify it is a directory on the opened fd.
        let file = std::fs::File::open(dir).map_err(|e| format!("cannot open folder: {e}"))?;
        if !file.metadata().map_err(|e| format!("cannot inspect folder: {e}"))?.is_dir() {
            return Err("path is not a folder".into());
        }
        let fd = zbus::zvariant::Fd::from(OwnedFd::from(file));
        let conn = zbus::blocking::Connection::session().map_err(|e| format!("session bus unavailable: {e}"))?;
        let unique = conn.unique_name().ok_or_else(|| "session bus has no unique name".to_string())?;
        let token = next_handle_token();
        let req_path = portal_request_path(unique.as_str(), &token);

        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .map_err(|e| e.to_string())?
            .member("Response")
            .map_err(|e| e.to_string())?
            .path(req_path.as_str())
            .map_err(|e| e.to_string())?
            .build();
        // Subscribe before calling OpenFile so the Response signal cannot race ahead of us.
        let mut responses = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(1))
            .map_err(|e| format!("cannot watch portal response: {e}"))?;

        let mut options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        options.insert("handle_token", zbus::zvariant::Value::from(token.as_str()));

        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.OpenURI"),
                "OpenFile",
                &("", fd, options),
            )
            .map_err(|e| format!("OpenURI.OpenFile failed: {e}"))?;
        let _handle: zbus::zvariant::OwnedObjectPath = reply.body().deserialize().map_err(|e| format!("unexpected portal reply: {e}"))?;

        let msg = responses
            .next()
            .ok_or_else(|| "portal closed without responding".to_string())?
            .map_err(|e| format!("portal response error: {e}"))?;
        let (code, _results): (u32, HashMap<String, zbus::zvariant::OwnedValue>) =
            msg.body().deserialize().map_err(|e| format!("unexpected portal response: {e}"))?;
        match code {
            0 | 1 => Ok(()),
            other => Err(format!("portal refused request (code {other})")),
        }
    }

    fn open_with_xdg_open(dir: &Path) -> Result<(), String> {
        let mut child = Command::new("xdg-open")
            .arg(option_safe_arg(dir))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run xdg-open: {e}"))?;

        // Catch immediate failures (exit codes 1..4) without hanging if xdg-open waits on the app.
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            match child.try_wait().map_err(|e| format!("xdg-open wait failed: {e}"))? {
                Some(status) if status.success() => return Ok(()),
                Some(status) => return Err(format!("xdg-open exited with {status}")),
                None => std::thread::sleep(Duration::from_millis(25)),
            }
        }
        // Reap the process in the background once it exits so we do not leave a zombie.
        let _ = std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::path::Path;

    pub fn open_folder(dir: &Path) -> Result<(), String> {
        // Reveal an entry inside the folder so Finder / Explorer opens the folder itself.
        let target = std::fs::read_dir(dir)
            .ok()
            .and_then(|mut d| d.find_map(|e| e.ok().map(|e| e.path())))
            .unwrap_or_else(|| dir.to_path_buf());
        tauri_plugin_opener::reveal_item_in_dir(&target)
            .or_else(|_| tauri_plugin_opener::open_path(folder_of(&target), None::<&str>))
            .map_err(|e| e.to_string())
    }

    fn folder_of(p: &Path) -> String {
        let d = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
        d.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn sandboxed_prefers_portal_then_xdg_open() {
        assert_eq!(
            choose_linux_methods(true),
            &[LinuxOpenMethod::PortalOpenFile, LinuxOpenMethod::XdgOpen]
        );
    }

    #[test]
    fn unsandboxed_prefers_xdg_open_then_portal() {
        assert_eq!(
            choose_linux_methods(false),
            &[LinuxOpenMethod::XdgOpen, LinuxOpenMethod::PortalOpenFile]
        );
    }

    #[test]
    fn flatpak_detection_checks_marker_and_env() {
        assert!(is_flatpak_with(|p| p == Path::new("/.flatpak-info"), |_| None));
        assert!(is_flatpak_with(
            |_| false,
            |k| (k == "FLATPAK_ID").then(|| "org.dsdtoolbox.DsdToolbox".into())
        ));
        assert!(!is_flatpak_with(|_| false, |k| (k == "FLATPAK_ID").then(|| "".into())));
        assert!(!is_flatpak_with(|_| false, |_| None));
    }

    #[test]
    fn open_with_methods_falls_back_and_reports_errors() {
        let dir = Path::new("/tmp/dsdtb-test");
        let mut tried = Vec::new();
        let ok = open_with_methods(dir, choose_linux_methods(true), |m, _| {
            tried.push(m);
            if m == LinuxOpenMethod::PortalOpenFile {
                Err("portal down".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(ok, Ok(()));
        assert_eq!(tried, vec![LinuxOpenMethod::PortalOpenFile, LinuxOpenMethod::XdgOpen]);

        let err = open_with_methods(dir, choose_linux_methods(false), |m, _| Err(format!("{m:?} boom"))).unwrap_err();
        assert!(err.contains("XdgOpen boom"));
        assert!(err.contains("PortalOpenFile boom"));
    }

    #[test]
    fn portal_request_path_formats_sender_and_token() {
        assert_eq!(
            portal_request_path(":1.42", "dsdtb_7_1"),
            "/org/freedesktop/portal/desktop/request/1_42/dsdtb_7_1"
        );
    }

    #[test]
    fn dash_leading_path_is_option_safe() {
        assert_eq!(option_safe_arg(Path::new("-music")), std::ffi::OsStr::new("./-music"));
        assert_eq!(option_safe_arg(Path::new("/tmp/music")), std::ffi::OsStr::new("/tmp/music"));
    }

    #[test]
    fn empty_path_is_rejected() {
        assert!(open_folder("").is_err());
        assert!(open_folder("   ").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn missing_or_file_path_is_rejected() {
        let missing = PathBuf::from("/nonexistent/dsd-toolbox-missing-dir-99");
        assert!(platform::open_folder(&missing).is_err());
        let tmp = std::env::temp_dir().join(format!("dsdtb-open-folder-test-{}", std::process::id()));
        std::fs::write(&tmp, b"x").unwrap();
        let res = platform::open_folder(&tmp);
        let _ = std::fs::remove_file(&tmp);
        assert!(res.is_err());
    }

    /// Strips `//` comments, `/* ... */` comments, and blocks directly annotated with
    /// `#[cfg(test)]` or `#[cfg(not(target_os = "linux"))]` so only Linux runtime code remains.
    fn strip_non_linux_and_comments(src: &str) -> String {
        let mut no_comments = String::with_capacity(src.len());
        let bytes = src.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            } else {
                no_comments.push(bytes[i] as char);
                i += 1;
            }
        }

        let lines: Vec<&str> = no_comments.lines().collect();
        let mut out = String::new();
        let mut skip_depth: usize = 0;
        let mut wait_for_brace = false;
        let mut idx = 0;
        while idx < lines.len() {
            let line = lines[idx];
            let trimmed = line.trim();
            if skip_depth == 0 && !wait_for_brace && (trimmed == "#[cfg(test)]" || trimmed == r#"#[cfg(not(target_os = "linux"))]"#) {
                wait_for_brace = true;
                idx += 1;
                continue;
            }
            if wait_for_brace || skip_depth > 0 {
                for ch in line.chars() {
                    if ch == '{' {
                        skip_depth += 1;
                        wait_for_brace = false;
                    } else if ch == '}' && skip_depth > 0 {
                        skip_depth -= 1;
                    }
                }
                idx += 1;
                continue;
            }
            out.push_str(line);
            out.push('\n');
            idx += 1;
        }
        out
    }

    #[test]
    fn linux_code_paths_never_call_reveal_or_filemanager1() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let forbidden = [
            "FileManager1",
            "ShowItems",
            "reveal_item_in_dir",
            "reveal_items_in_dir",
            "OpenDirectory",
        ];

        for rel in ["src/main.rs", "src/open_folder.rs"] {
            let src = std::fs::read_to_string(manifest_dir.join(rel)).unwrap();
            let linux_code = strip_non_linux_and_comments(&src);
            for term in forbidden {
                assert!(!linux_code.contains(term), "{rel} contains forbidden Linux call/token: {term}");
            }
        }

        let flatpak_script = std::fs::read_to_string(manifest_dir.join("../flatpak/build.sh")).unwrap();
        assert!(
            !flatpak_script.contains("FileManager1"),
            "flatpak/build.sh must not request org.freedesktop.FileManager1"
        );
    }
}
