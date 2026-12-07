//! The system-wide lookup shortcut: the person selects a word in any application and presses
//! Ctrl+Alt+K. Sözlük copies the selection, hands it to the window and the window puts the
//! clipboard back. Only Windows has it so far ([`SUPPORTED`]).

use crate::turkish::is_word_char;

/// Whether this system has the shortcut; the switch is not shown where it does not.
pub const SUPPORTED: bool = cfg!(windows);

/// What one press brought: the text that was copied, if something new was copied, and the
/// clipboard's text from before, to put back.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Grab {
    pub text: Option<String>,
    pub previous: Option<String>,
}

/// What to do with the copied text.
#[derive(Debug, PartialEq, Eq)]
pub enum Picked {
    /// One word: look it up.
    Word(String),
    /// Longer text: the check page.
    Text(String),
    /// Nothing usable: only bring the window forward.
    Nothing,
}

/// The longest text sent to the check page, as for "Check what I copy".
const LONGEST: usize = 4000;

/// A word has its punctuation and quotes taken off both ends (`«ağaç»`, `kalem,`); text with
/// a space inside is a text to check.
pub fn pick(copied: &str) -> Picked {
    let text = copied.trim();
    let word = text.trim_matches(|c: char| !is_word_char(c));
    if word.is_empty() || text.chars().count() > LONGEST {
        Picked::Nothing
    } else if text.contains(char::is_whitespace) {
        Picked::Text(text.to_string())
    } else {
        Picked::Word(word.to_string())
    }
}

/// What to do with the clipboard once the press's copy is read.
#[derive(Debug, PartialEq, Eq)]
pub enum Restore {
    /// The clipboard held text before: put it back.
    Text(String),
    /// It held no text (an image, files) or nothing: the copied word must not stay in it.
    Clear,
}

/// How the clipboard is put back, and the text "Check what I copy" must take for already seen:
/// always the word the shortcut copied, since the clipboard holds that, the old text or nothing
/// only after the restore, and none of them is new text for it.
pub fn restore_plan(copied: &str, previous: Option<String>) -> (Restore, String) {
    match previous {
        Some(p) => (Restore::Text(p.clone()), p),
        None => (Restore::Clear, copied.to_string()),
    }
}

/// Empties the clipboard (Windows; elsewhere the shortcut does not exist).
pub fn clear_clipboard() {
    #[cfg(windows)]
    imp::clear_clipboard();
}

#[cfg(windows)]
pub use imp::Hotkey;

/// Held while the shortcut is registered; dropping it unregisters.
#[cfg(not(windows))]
#[allow(dead_code)]
pub struct Hotkey;

/// Registers the shortcut and calls `on_press` (on a thread of its own) for each press. Fails,
/// with the system's words, when another application holds the key.
#[cfg(not(windows))]
pub fn start(_on_press: impl Fn(Grab) + Send + 'static) -> Result<Hotkey, String> {
    Err("not supported on this system".into())
}

#[cfg(windows)]
pub use imp::start;

#[cfg(windows)]
mod imp {
    use super::Grab;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
        MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, SendInput, UnregisterHotKey, VK_CONTROL,
        VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
    };

    /// Ctrl+Alt+K. Not Ctrl+Alt+S: Ctrl+Alt is AltGr, and AltGr+S types ß, µ or ś on the
    /// Turkish Q, Turkish F, Polish and US-International layouts.
    const MODS: u32 = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    const KEY_K: u16 = 0x4B;
    const KEY_C: u16 = 0x43;
    const ID: i32 = 1;

    /// Held while the shortcut is registered; dropping it unregisters.
    pub struct Hotkey {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for Hotkey {
        fn drop(&mut self) {
            // SAFETY: plain call; a thread that has gone makes it fail, which is fine.
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    pub fn start(on_press: impl Fn(Grab) + Send + 'static) -> Result<Hotkey, String> {
        let (tx, rx) = mpsc::sync_channel::<Result<u32, String>>(1);
        let thread = std::thread::Builder::new()
            .name("lookup-shortcut".into())
            .spawn(move || run(&tx, &on_press))
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(thread_id)) => Ok(Hotkey {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("the shortcut thread did not answer".into()),
        }
    }

    /// The thread of the shortcut: it registers the key, tells `start`, and takes the messages.
    fn run(ready: &mpsc::SyncSender<Result<u32, String>>, on_press: &dyn Fn(Grab)) {
        // SAFETY: a zeroed MSG is a valid empty message; the calls take pointers to it.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            // The first call into user32 gives this thread its message queue, which
            // `PostThreadMessageW` needs.
            PeekMessageW(&mut msg, std::ptr::null_mut() as HWND, 0, 0, PM_NOREMOVE);
            if RegisterHotKey(std::ptr::null_mut(), ID, MODS, u32::from(KEY_K)) == 0 {
                let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                return;
            }
            let _ = ready.send(Ok(GetCurrentThreadId()));
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    on_press(grab());
                }
            }
            UnregisterHotKey(std::ptr::null_mut(), ID);
        }
    }

    fn held(vk: u16) -> bool {
        // SAFETY: plain call. The high bit is "is down".
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }

    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send(inputs: &[INPUT]) {
        // SAFETY: the pointer and the count come from the same slice.
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    pub fn clear_clipboard() {
        // SAFETY: plain calls; the clipboard is closed again when it was opened.
        unsafe {
            for _ in 0..10 {
                if OpenClipboard(std::ptr::null_mut()) != 0 {
                    EmptyClipboard();
                    CloseClipboard();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// Copies what is selected in the application in front. The keys of the shortcut are still
    /// down when the press arrives, so they are waited out: the copy must not be Ctrl+Alt+C.
    fn grab() -> Grab {
        let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, KEY_K];
        let deadline = Instant::now() + Duration::from_secs(1);
        while keys.iter().any(|&k| held(k)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Still held at the deadline: let them go for the application.
        let stuck: Vec<INPUT> = keys
            .iter()
            .filter(|&&k| k != KEY_K && held(k))
            .map(|&k| key(k, true))
            .collect();
        if !stuck.is_empty() {
            send(&stuck);
        }
        let previous = mdshared_ui::platform::clipboard_text();
        // SAFETY: plain call.
        let seq = unsafe { GetClipboardSequenceNumber() };
        send(&[
            key(VK_CONTROL, false),
            key(KEY_C, false),
            key(KEY_C, true),
            key(VK_CONTROL, true),
        ]);
        let until = Instant::now() + Duration::from_millis(500);
        let mut changed = false;
        while Instant::now() < until {
            // SAFETY: plain call.
            if unsafe { GetClipboardSequenceNumber() } != seq {
                changed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let text = if changed {
            // Some applications set the formats in steps.
            std::thread::sleep(Duration::from_millis(20));
            mdshared_ui::platform::clipboard_text()
        } else {
            None
        };
        Grab { text, previous }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_is_put_back_or_cleared() {
        assert_eq!(
            restore_plan("kalem", Some("eski".into())),
            (Restore::Text("eski".into()), "eski".into())
        );
        // An image or files before: nothing to put back, and the word is not new text.
        assert_eq!(
            restore_plan("kalem", None),
            (Restore::Clear, "kalem".into())
        );
    }

    #[test]
    fn a_word_loses_its_punctuation() {
        assert_eq!(pick("  kalem, "), Picked::Word("kalem".into()));
        assert_eq!(pick("«ağaç»"), Picked::Word("ağaç".into()));
        assert_eq!(pick("\"İstanbul\"\r\n"), Picked::Word("İstanbul".into()));
    }

    #[test]
    fn more_than_a_word_is_a_text_to_check() {
        assert_eq!(pick(" iki kelime "), Picked::Text("iki kelime".into()));
        assert_eq!(pick("bir\niki"), Picked::Text("bir\niki".into()));
    }

    #[test]
    fn nothing_usable_is_nothing() {
        assert_eq!(pick(""), Picked::Nothing);
        assert_eq!(pick("   "), Picked::Nothing);
        assert_eq!(pick("..."), Picked::Nothing);
        assert_eq!(pick("123"), Picked::Nothing);
        assert_eq!(pick(&"a ".repeat(3000)), Picked::Nothing);
    }
}
