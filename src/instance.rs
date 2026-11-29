//! One running Sözlük. A second launch hands its command line to the window that is already open
//! and ends; the window comes forward and does what the arguments ask ([`crate::launch`]).
//!
//! On Windows this is the toolkit's `single_mutex` (a named mutex and a record that both go away
//! with the process, however it ends) with `handover` (the command line in a `WM_COPYDATA`).
//! Elsewhere it is the toolkit's `single`: an authenticated loopback port recorded beside a
//! settings path, guarded by a file lock that the system releases when the process dies. In both
//! a crashed instance cannot block the next launch.
//!
//! `--demo` launches are an application of their own (`sozluk-demo`), so a trial never reaches,
//! or is reached by, the user's own Sözlük.
//!
//! A launch that cannot reach the instance that holds the claim (hung, or run as administrator)
//! opens a window of its own rather than ending without a word.

use winit::window::Window;

/// The application's name for the hand-over: demo runs have their own.
pub fn app_id(demo: bool) -> &'static str {
    if demo { "sozluk-demo" } else { "sozluk" }
}

/// What this launch is.
pub enum Claim {
    /// Open the window; keep the [`Instance`] for as long as it runs.
    First(Instance),
    /// The running instance took the arguments: end.
    HandedOver,
}

pub use imp::Instance;

/// Takes the single instance of this kind (`demo` or not), or hands `args` (the command line after
/// the program's name) to the one that runs. Call it before anything touches the data folder.
pub fn claim(demo: bool, args: &[String]) -> Claim {
    imp::claim(app_id(demo), demo, args)
}

#[cfg(windows)]
mod imp {
    use super::{Claim, Window};
    use mdshared_app::single_mutex::{self, Guard};
    use mdshared_ui::handover;
    use std::ffi::OsString;
    use std::time::Duration;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// How long a second launch waits for a first one that is still starting.
    const WAIT: Duration = Duration::from_secs(5);

    /// The claim on being the one instance; empty for a launch that runs beside one it could not
    /// reach.
    #[derive(Default)]
    pub struct Instance {
        guard: Option<Guard>,
        app: &'static str,
    }

    pub fn claim(app: &'static str, _demo: bool, args: &[String]) -> Claim {
        let first = |guard| Claim::First(Instance { guard, app });
        let running = match single_mutex::acquire(app) {
            single_mutex::Instance::First(g) => return first(Some(g)),
            single_mutex::Instance::Running(r) => r,
        };
        if let Some(window) = running.wait_window(WAIT) {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            // Sent once: a message that timed out may still arrive.
            if single_mutex::send(app, window, &args) {
                single_mutex::bring_forward(window);
                return Claim::HandedOver;
            }
        }
        // The other one may have gone meanwhile.
        match single_mutex::acquire(app) {
            single_mutex::Instance::First(g) => first(Some(g)),
            single_mutex::Instance::Running(_) => first(None),
        }
    }

    impl Instance {
        /// Starts taking hand-overs on `window`, and publishes it for the next launch to find.
        /// `wake` is called for each; take them with [`Instance::take`].
        pub fn attach(&mut self, window: &Window, wake: impl Fn() + Send + 'static) {
            let Some(guard) = &self.guard else { return };
            if !handover::listen(window, self.app, wake) {
                return;
            }
            // Listening before publishing: whoever finds the window can reach it.
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(h) = handle.as_raw()
            {
                guard.publish_window(h.hwnd.get());
            }
        }

        /// The command lines handed over since the last call.
        pub fn take(&mut self, window: &Window) -> Vec<Vec<String>> {
            handover::take(window)
                .into_iter()
                .map(|args| {
                    args.iter()
                        .map(|a| a.to_string_lossy().into_owned())
                        .collect()
                })
                .collect()
        }

        /// Gives the claim up: a launch from now on is the first. Called when quitting.
        pub fn release(&mut self) {
            self.guard = None;
        }
    }
}

/// The hand-over through the toolkit's `single`. Built for the tests on Windows too, so that the
/// round trip runs on all three systems.
#[cfg(any(not(windows), test))]
mod port {
    use mdshared_app::single::{self, Listener};
    use mdshared_app::sister::{Delivery, Request};
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};

    /// The document name a hand-over travels under: a request about a document without a file.
    const DOC: &str = "sozluk-args";

    /// The arguments as one text, each ended by a NUL, which no argument can hold (an argument can
    /// hold a line break).
    pub fn encode(args: &[String]) -> String {
        args.iter().flat_map(|a| [a.as_str(), "\0"]).collect()
    }

    /// [`encode`]'s arguments back.
    pub fn decode(text: &str) -> Vec<String> {
        text.split_terminator('\0').map(str::to_string).collect()
    }

    fn request(args: &[String]) -> Request {
        Request {
            text: Some(encode(args)),
            ..Request::document(DOC, "")
        }
    }

    type Wake = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

    /// A registered listener: the requests that came, and what to call when one does (set once
    /// there is a window to wake).
    pub struct Port {
        listener: Listener<Request>,
        wake: Wake,
    }

    pub enum Claimed {
        /// Nothing runs and this launch listens (`None` when it could not).
        First(Option<Port>),
        HandedOver,
    }

    pub fn claim(app: &str, settings: &Path, args: &[String]) -> Claimed {
        let deliver = || single::deliver_request(app, settings, &request(args)) == Delivery::Taken;
        if deliver() {
            return Claimed::HandedOver;
        }
        let wake: Wake = Arc::default();
        let call = wake.clone();
        let listener =
            single::listen_unresolved_requests_waking_guarded(app, settings, move || {
                if let Some(wake) = &*call.lock().unwrap_or_else(PoisonError::into_inner) {
                    wake();
                }
            });
        match listener {
            Some(listener) => Claimed::First(Some(Port { listener, wake })),
            // Another launch registered between the two: it takes them.
            None if deliver() => Claimed::HandedOver,
            None => Claimed::First(None),
        }
    }

    impl Port {
        /// Calls `wake` for each hand-over from now on, and once now for those already here.
        pub fn attach(&self, wake: impl Fn() + Send + 'static) {
            let mut slot = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
            // Set first, then called: a hand-over from before is not left waiting.
            wake();
            *slot = Some(Box::new(wake));
        }

        /// The command lines handed over since the last call.
        pub fn take(&self) -> Vec<Vec<String>> {
            self.listener
                .try_iter()
                .filter(|r| r.doc.as_deref() == Some(DOC))
                .map(|r| decode(r.text.as_deref().unwrap_or_default()))
                .collect()
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::port::{self, Claimed, Port};
    use super::{Claim, Window};
    use std::path::PathBuf;

    /// The claim on being the one instance; empty for a launch that runs beside one it could not
    /// reach, or with no data folder.
    #[derive(Default)]
    pub struct Instance {
        port: Option<Port>,
    }

    /// The path the instance is recorded beside. Demo runs have a folder of their own.
    fn settings(demo: bool) -> Option<PathBuf> {
        let mut dir = mdshared_app::settings::data_dir(crate::prefs::APP)?;
        if demo {
            dir.push("demo");
        }
        Some(dir.join("settings.ini"))
    }

    pub fn claim(app: &'static str, demo: bool, args: &[String]) -> Claim {
        let Some(settings) = settings(demo) else {
            return Claim::First(Instance::default());
        };
        match port::claim(app, &settings, args) {
            Claimed::First(port) => Claim::First(Instance { port }),
            Claimed::HandedOver => Claim::HandedOver,
        }
    }

    impl Instance {
        /// Starts waking the window for hand-overs; take them with [`Instance::take`].
        pub fn attach(&mut self, _window: &Window, wake: impl Fn() + Send + 'static) {
            if let Some(port) = &self.port {
                port.attach(wake);
            }
        }

        /// The command lines handed over since the last call.
        pub fn take(&mut self, _window: &Window) -> Vec<Vec<String>> {
            self.port.as_ref().map(Port::take).unwrap_or_default()
        }

        /// Gives the claim up: a launch from now on is the first. Called when quitting.
        pub fn release(&mut self) {
            self.port = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::port::{Claimed, claim, decode, encode};
    use super::*;
    use std::time::{Duration, Instant};

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn arguments_come_back_as_they_were_sent() {
        for args in [
            &[][..],
            &["--word", "kalem"],
            &[""],
            &["--check", "", "--tab", "check"],
            &["--check", "bir\niki\r\n?text=3 ğüşİ", "a b"],
        ] {
            let args = strings(args);
            assert_eq!(decode(&encode(&args)), args, "{args:?}");
        }
    }

    #[test]
    fn demo_runs_are_an_application_of_their_own() {
        assert_ne!(app_id(true), app_id(false));
    }

    #[test]
    fn a_second_launch_hands_its_arguments_to_the_first_until_it_is_gone() {
        let dir = std::env::temp_dir().join(format!("sozluk-single-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = dir.join("settings.ini");
        let app = "sozluk-test";
        let Claimed::First(Some(first)) = claim(app, &settings, &[]) else {
            panic!("nothing ran, so this is the first");
        };
        let args = strings(&["--check", "bir\niki ğ", "--word", "kalem"]);
        // One before there is a window to wake, one after.
        assert!(matches!(claim(app, &settings, &args), Claimed::HandedOver));
        let (woken, wakes) = std::sync::mpsc::channel();
        first.attach(move || {
            let _ = woken.send(());
        });
        wakes.try_recv().expect("woken once for what came before");
        assert!(matches!(claim(app, &settings, &[]), Claimed::HandedOver));
        wakes
            .recv_timeout(Duration::from_secs(5))
            .expect("woken for a hand-over");
        // The answer comes before the wake, but after the requests are queued.
        let end = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        while got.len() < 2 && Instant::now() < end {
            got.extend(first.take());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got, [args, Vec::new()]);
        drop(first);
        assert!(
            matches!(claim(app, &settings, &[]), Claimed::First(Some(_))),
            "a launch after the first has gone is the first"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
