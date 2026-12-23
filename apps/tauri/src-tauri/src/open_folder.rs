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

#[cfg(any(target_os = "linux", all(test, unix)))]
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
    use futures_lite::{Stream, StreamExt};
    use std::collections::HashMap;
    use std::os::fd::OwnedFd;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use zbus::message::Type;
    use zbus::{Connection, MatchRule, Message, MessageStream};

    const BUS_NAME: &str = "org.freedesktop.DBus";
    const BUS_PATH: &str = "/org/freedesktop/DBus";
    const PORTAL_NAME: &str = "org.freedesktop.portal.Desktop";
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";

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

    fn open_with_portal(dir: &Path) -> Result<(), String> {
        // Open the folder descriptor first and verify it is a directory on the opened fd.
        let file = std::fs::File::open(dir).map_err(|e| format!("cannot open folder: {e}"))?;
        if !file.metadata().map_err(|e| format!("cannot inspect folder: {e}"))?.is_dir() {
            return Err("path is not a folder".into());
        }
        zbus::block_on(ask_portal(file.into()))
    }

    async fn ask_portal(folder: OwnedFd) -> Result<(), String> {
        let conn = Connection::session().await.map_err(|e| format!("session bus unavailable: {e}"))?;
        // One unfiltered stream, made before the call: it holds the portal's answer and the loss of the portal in
        // the order the bus sent them, even when they arrive before the reply that names the request.
        let messages = MessageStream::from(&conn);
        for rule in [response_rule(), portal_owner_rule()] {
            let rule = rule.map_err(|e| e.to_string())?.to_string();
            conn.call_method(Some(BUS_NAME), BUS_PATH, Some(BUS_NAME), "AddMatch", &rule)
                .await
                .map_err(|e| format!("cannot watch the portal: {e}"))?;
        }

        let options: HashMap<&str, zbus::Variant<'_>> = HashMap::new();
        let reply = conn
            .call_method(
                Some(PORTAL_NAME),
                PORTAL_PATH,
                Some("org.freedesktop.portal.OpenURI"),
                "OpenFile",
                &("", zbus::Fd::from(folder), options),
            )
            .await
            .map_err(|e| format!("OpenURI.OpenFile failed: {e}"))?;
        let request: zbus::OwnedObjectPath = reply.body().deserialize().map_err(|e| format!("unexpected portal reply: {e}"))?;
        let header = reply.header();
        let portal = header.sender().ok_or("portal reply has no sender")?;
        wait_for_answer(messages, request.as_str(), portal.as_str()).await
    }

    fn response_rule() -> zbus::Result<MatchRule<'static>> {
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(PORTAL_NAME)
            .interface(REQUEST_INTERFACE)
            .member("Response")
            .build()
    }

    fn portal_owner_rule() -> zbus::Result<MatchRule<'static>> {
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS_NAME)
            .interface(BUS_NAME)
            .member("NameOwnerChanged")
            .arg(0, PORTAL_NAME)
            .build()
    }

    /// Waits until the portal answers `request` or goes away. There is no time limit: the portal may be showing
    /// an application chooser, which stays open for as long as the user likes.
    pub(super) async fn wait_for_answer<S>(mut messages: S, request: &str, portal: &str) -> Result<(), String>
    where
        S: Stream<Item = zbus::Result<Message>> + Unpin,
    {
        while let Some(msg) = messages.next().await {
            let msg = msg.map_err(|e| format!("session bus error: {e}"))?;
            if let Some(answer) = portal_answer(&msg, request, portal) {
                return answer;
            }
        }
        Err("session bus closed before the portal answered".into())
    }

    /// What `msg` says about our request, or `None` when it is about something else. `portal` is the unique name
    /// that took the request; a portal that starts or restarts before that is not a loss.
    fn portal_answer(msg: &Message, request: &str, portal: &str) -> Option<Result<(), String>> {
        if msg.message_type() != Type::Signal {
            return None;
        }
        let header = msg.header();
        let sender = header.sender()?.as_str();
        let interface = header.interface()?.as_str();
        let body = msg.body();
        match header.member()?.as_str() {
            "Response" if interface == REQUEST_INTERFACE && sender == portal && header.path()?.as_str() == request => {
                Some(match body.deserialize::<(u32, HashMap<String, zbus::OwnedVariant>)>() {
                    Ok((0 | 1, _)) => Ok(()),
                    Ok((code, _)) => Err(format!("portal refused request (code {code})")),
                    Err(e) => Err(format!("unexpected portal response: {e}")),
                })
            }
            "NameOwnerChanged" if interface == BUS_NAME && sender == BUS_NAME => {
                let (name, old_owner, _new_owner): (&str, &str, &str) = body.deserialize().ok()?;
                (name == PORTAL_NAME && old_owner == portal).then(|| Err("portal went away before it answered".into()))
            }
            _ => None,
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

    #[cfg(unix)]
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

    #[cfg(target_os = "linux")]
    mod portal_wait {
        use super::super::platform::wait_for_answer;
        use futures_lite::{stream, StreamExt};
        use std::collections::HashMap;
        use zbus::Message;

        const REQUEST: &str = "/org/freedesktop/portal/desktop/request/1_42/t1";
        const PORTAL: &str = ":1.7";

        fn response(sender: &str, path: &str, code: u32) -> Message {
            Message::signal(path, "org.freedesktop.portal.Request", "Response")
                .sender(sender)
                .build(&(code, HashMap::<&str, zbus::Variant<'_>>::new()))
                .unwrap()
        }

        fn owner_changed(name: &str, old: &str, new: &str) -> Message {
            Message::signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged")
                .sender("org.freedesktop.DBus")
                .build(&(name, old, new))
                .unwrap()
        }

        /// The result after `messages` on a bus that then stays open and silent; `None` when still waiting.
        fn wait(messages: Vec<Message>) -> Option<Result<(), String>> {
            let messages = stream::iter(messages.into_iter().map(Ok)).chain(stream::pending());
            zbus::block_on(futures_lite::future::poll_once(wait_for_answer(messages, REQUEST, PORTAL)))
        }

        #[test]
        fn portal_that_goes_away_ends_the_wait() {
            let gone = wait(vec![owner_changed("org.freedesktop.portal.Desktop", PORTAL, "")]);
            assert!(gone.unwrap().unwrap_err().contains("went away"));
            let replaced = wait(vec![owner_changed("org.freedesktop.portal.Desktop", PORTAL, ":1.9")]);
            assert!(replaced.unwrap().is_err());
        }

        #[test]
        fn portal_started_by_the_call_is_not_a_loss() {
            let start = || {
                vec![
                    owner_changed("org.freedesktop.portal.Desktop", ":1.5", ""),
                    owner_changed("org.freedesktop.portal.Desktop", "", PORTAL),
                ]
            };
            assert_eq!(wait(start()), None);
            let mut answered = start();
            answered.push(response(PORTAL, REQUEST, 0));
            assert_eq!(wait(answered), Some(Ok(())));
        }

        #[test]
        fn answer_sent_before_the_portal_leaves_counts() {
            let messages = vec![
                response(PORTAL, REQUEST, 0),
                owner_changed("org.freedesktop.portal.Desktop", PORTAL, ""),
            ];
            assert_eq!(wait(messages), Some(Ok(())));
        }

        #[test]
        fn response_codes_are_reported() {
            assert_eq!(wait(vec![response(PORTAL, REQUEST, 1)]), Some(Ok(())));
            assert!(wait(vec![response(PORTAL, REQUEST, 2)]).unwrap().is_err());
        }

        #[test]
        fn other_requests_senders_and_names_are_ignored() {
            let messages = vec![
                response(PORTAL, "/org/freedesktop/portal/desktop/request/1_43/t1", 2),
                response(":1.66", REQUEST, 2),
                owner_changed("org.freedesktop.Notifications", PORTAL, ""),
            ];
            assert_eq!(wait(messages), None);
        }

        #[test]
        fn closed_bus_ends_the_wait() {
            let end = zbus::block_on(wait_for_answer(stream::empty(), REQUEST, PORTAL));
            assert!(end.unwrap_err().contains("bus closed"));
        }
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
