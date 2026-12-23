//! Questions on the terminal. While a password is typed the echo is off; the terminal gets its own
//! settings back after the answer, and also when a signal (Ctrl-C) ends the program at the prompt.

use std::io::{BufRead, IsTerminal, Write};

/// One line from standard input. On a terminal the prompt goes to standard error first; for a
/// `secret` the echo is off meanwhile, or a warning says that it is not.
pub fn read_line(prompt: &str, secret: bool) -> Option<String> {
    let tty = std::io::stdin().is_terminal();
    let hidden = if tty && secret {
        let h = echo::Hidden::new();
        if let Err(e) = &h {
            eprintln!("warning: cannot switch off the terminal's echo ({e}): the password will be visible");
        }
        h.ok()
    } else {
        None
    };
    if tty {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
    }
    let mut line = String::new();
    let n = std::io::stdin().lock().read_line(&mut line).ok();
    if hidden.is_some() {
        drop(hidden);
        eprintln!(); // the Enter was not echoed either
    }
    (n? > 0).then(|| line.trim_end_matches(['\r', '\n']).to_string())
}

#[cfg(unix)]
mod echo {
    use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions, Termios};
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
    use std::io::{stdin, Error, ErrorKind, Result};
    use std::sync::{Arc, Mutex, PoisonError};

    /// The terminal's settings from before, while the echo is off.
    type Saved = Arc<Mutex<Option<Termios>>>;

    /// The echo of standard input's terminal is off as long as this lives.
    pub struct Hidden(Saved);

    impl Hidden {
        pub fn new() -> Result<Hidden> {
            let saved = Saved::default();
            // The handler comes first, so that no signal finds the echo off without it. Its thread
            // stays after the prompt: signal-hook does not give a signal its default action back.
            let mut signals = signal_hook::iterator::Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
            let state = saved.clone();
            std::thread::Builder::new().name("prompt-signals".into()).spawn(move || {
                for signal in signals.forever() {
                    restore(&state);
                    let _ = signal_hook::low_level::emulate_default_handler(signal);
                }
            })?;

            let hidden = Hidden(saved);
            // Held until the echo is off: a signal in between waits, then restores.
            let mut state = hidden.0.lock().unwrap_or_else(PoisonError::into_inner);
            let before = tcgetattr(stdin())?;
            let mut off = before.clone();
            off.local_modes.remove(LocalModes::ECHO);
            *state = Some(before);
            tcsetattr(stdin(), OptionalActions::Now, &off)?;
            // tcsetattr also succeeds when only a part of the change was made.
            if tcgetattr(stdin())?.local_modes.contains(LocalModes::ECHO) {
                return Err(Error::new(ErrorKind::Unsupported, "the terminal keeps it on"));
            }
            drop(state);
            Ok(hidden)
        }
    }

    impl Drop for Hidden {
        fn drop(&mut self) {
            restore(&self.0);
        }
    }

    fn restore(saved: &Saved) {
        if let Some(t) = saved.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = tcsetattr(stdin(), OptionalActions::Now, &t);
        }
    }
}

#[cfg(not(unix))]
mod echo {
    /// Has no value: the echo is never off here.
    pub enum Hidden {}

    impl Hidden {
        pub fn new() -> std::io::Result<Hidden> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "not supported on this system"))
        }
    }
}
