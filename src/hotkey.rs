//! The system-wide lookup shortcut: the person selects a word in any application and presses
//! Ctrl+Alt+K. Sözlük copies the selection, puts the clipboard back as it was (every format it
//! held: text, rich text, images, files) and hands the text to the window. Only Windows has it
//! so far ([`SUPPORTED`]).

use crate::turkish::is_word_char;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether this system has the shortcut; the switch is not shown where it does not.
pub const SUPPORTED: bool = cfg!(windows);

/// Up while a press is copying and putting the clipboard back, the wait for a late copy
/// included. "Check what I copy" does not look at the clipboard meanwhile: what it would see is
/// the shortcut's copy, not the person's.
static GRABBING: AtomicBool = AtomicBool::new(false);

/// Whether a press of the shortcut has the clipboard now.
pub fn grabbing() -> bool {
    GRABBING.load(Ordering::SeqCst)
}

/// What one press brought: the text that was copied, if the application in front copied
/// something; the clipboard's text from before; and whether the clipboard was put back.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Grab {
    pub text: Option<String>,
    pub previous: Option<String>,
    pub restored: bool,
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

/// A word has its punctuation and quotes taken off both ends (`«ağaç»`, `kalem,`), and a suffix
/// after an apostrophe (`Ankara'da`, `Kaan’ın`) off its end, as the checker skips it; a word
/// the dictionary has with its apostrophe (`Kur'an`, for which `known` says yes) keeps it. Text
/// with a space inside is a text to check.
pub fn pick(copied: &str, known: impl Fn(&str) -> bool) -> Picked {
    let text = copied.trim();
    let word = text.trim_matches(|c: char| !is_word_char(c));
    if word.is_empty() || text.chars().count() > LONGEST {
        Picked::Nothing
    } else if text.contains(char::is_whitespace) {
        Picked::Text(text.to_string())
    } else {
        Picked::Word(without_suffix(word, known))
    }
}

/// `Ankara'da` → `Ankara`: the part before the apostrophe, when only letters follow it and the
/// whole is not a word of its own.
fn without_suffix(word: &str, known: impl Fn(&str) -> bool) -> String {
    let typed = word.replace('’', "'");
    if known(&typed) {
        return typed;
    }
    match word.split_once(['\'', '’']) {
        Some((stem, suffix))
            if !stem.is_empty() && !suffix.is_empty() && suffix.chars().all(is_word_char) =>
        {
            stem.to_string()
        }
        _ => word.to_string(),
    }
}

/// The text "Check what I copy" must take for already seen once the press is done: the old
/// text when the clipboard was put back, else the copied text, which is still on it. Neither is
/// new text for it.
pub fn seen(copied: &str, previous: Option<String>, restored: bool) -> String {
    match previous {
        Some(p) if restored => p,
        _ => copied.to_string(),
    }
}

/// Window classes of consoles and terminals. Ctrl+C there with nothing selected stops the
/// command that is running, so the shortcut sends no copy to them.
const TERMINALS: &[&str] = &[
    "ConsoleWindowClass",            // conhost: cmd, PowerShell
    "CASCADIA_HOSTING_WINDOW_CLASS", // Windows Terminal
    "mintty",                        // Git Bash, Cygwin, MSYS2
    "PuTTY",
    "KiTTY",
    "VirtualConsoleClass",    // ConEmu, Cmder
    "org.wezfurlong.wezterm", // WezTerm
    "TMobaXtermForm",         // MobaXterm
];

/// Whether a window of this class is a console or a terminal.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn is_terminal(class: &str) -> bool {
    TERMINALS.iter().any(|t| t.eq_ignore_ascii_case(class))
}

/// Standard clipboard formats the shortcut treats by name.
#[cfg_attr(not(windows), allow(dead_code))]
mod cf {
    pub const BITMAP: u32 = 2;
    pub const METAFILEPICT: u32 = 3;
    pub const PALETTE: u32 = 9;
    pub const UNICODETEXT: u32 = 13;
    pub const ENHMETAFILE: u32 = 14;
}

/// Registered formats that only mean something to OLE's live data object: put back after it is
/// gone, they would send a paste looking for it. The formats it offered with them (text, HTML,
/// RTF, images, the embedding's own data) are kept, so what is lost is only the link to the
/// application that copied.
const OLE_ONLY: &[&str] = &["Ole Private Data", "DataObject"];

/// Whether a clipboard format is saved before the copy and put back after it. Most formats hold
/// their data in memory the system can read and copy (an `HGLOBAL`); the others are left out:
///
/// - `CF_BITMAP` and `CF_METAFILEPICT` are left out because the system makes them again from
///   `CF_DIB` and `CF_ENHMETAFILE`, which are kept (it offers those for any bitmap or metafile);
///   `CF_ENHMETAFILE` is a handle and is copied as one.
/// - `CF_PALETTE` and the GDI object range hold handles that cannot be copied as memory. A
///   palette goes with a bitmap that is kept as `CF_DIB`, which carries its own colours.
/// - Owner display and the private range: their data belongs to the application that put it
///   there and does not outlive its ownership.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn kept(format: u32, name: &str) -> bool {
    match format {
        cf::BITMAP | cf::METAFILEPICT | cf::PALETTE => false,
        0x80..=0x8F => false,   // CF_OWNERDISPLAY and the CF_DSP* formats
        0x200..=0x3FF => false, // CF_PRIVATEFIRST..CF_GDIOBJLAST
        0xC000.. => !OLE_ONLY.contains(&name),
        _ => true,
    }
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
    use super::{GRABBING, Grab, cf, is_terminal, kept};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CopyEnhMetaFileW, DeleteEnhMetaFile};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
        GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber, OpenClipboard,
        RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
        MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, SendInput, UnregisterHotKey, VK_CONTROL,
        VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, GetForegroundWindow, GetMessageW,
        GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY,
        WM_QUIT,
    };
    use windows_sys::core::BOOL;

    /// Ctrl+Alt+K. Not Ctrl+Alt+S: Ctrl+Alt is AltGr, and AltGr+S types ß, µ or ś on the
    /// Turkish Q, Turkish F, Polish and US-International layouts.
    const MODS: u32 = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    const KEY_K: u16 = 0x4B;
    const KEY_C: u16 = 0x43;
    const ID: i32 = 1;
    /// How long the application in front has to copy before the window is told nothing came.
    const COPY_WAIT: Duration = Duration::from_millis(500);
    /// How much longer a copy that comes late is waited for, so that the clipboard is still
    /// put back after it.
    const LATE_WAIT: Duration = Duration::from_secs(2);
    /// The most clipboard data kept for putting back. A format that would go over it is lost
    /// (a huge image, say); the rest are kept.
    const MOST: usize = 256 << 20;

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

    /// Lowers [`GRABBING`] when the press is done, however it ends.
    struct Busy;

    impl Busy {
        fn new() -> Busy {
            GRABBING.store(true, Ordering::SeqCst);
            Busy
        }
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            GRABBING.store(false, Ordering::SeqCst);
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
                    let _busy = Busy::new();
                    press(on_press);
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

    fn sequence() -> u32 {
        // SAFETY: plain call.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn class_of(w: HWND) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: the pointer and the length come from the same buffer.
        let n = unsafe { GetClassNameW(w, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn process_of(w: HWND) -> u32 {
        let mut pid = 0;
        // SAFETY: plain call with a pointer to a local.
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        pid
    }

    unsafe extern "system" fn add_process(w: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the `Vec` that `processes` passes, alive for the whole enumeration.
        let list = unsafe { &mut *(list as *mut Vec<u32>) };
        let pid = process_of(w);
        if !list.contains(&pid) {
            list.push(pid);
        }
        1
    }

    /// The processes of the window in front and of its child windows. An app of the Store
    /// draws in a child window of another process (the frame is ApplicationFrameHost's), and
    /// that process is the one that copies.
    fn processes(front: HWND) -> Vec<u32> {
        let mut list = Vec::new();
        if front.is_null() {
            return list;
        }
        list.push(process_of(front));
        // SAFETY: the callback reads `list` only during the call.
        unsafe {
            EnumChildWindows(
                front,
                Some(add_process),
                &mut list as *mut Vec<u32> as LPARAM,
            )
        };
        list
    }

    /// Whether the clipboard, open now, was set by the application in front. A clipboard with no
    /// owner window (set by a program that opened it without one) is taken for the one in front:
    /// it changed within the moment after the copy keys.
    fn from_front(front: &[u32]) -> bool {
        // SAFETY: plain call.
        let owner = unsafe { GetClipboardOwner() };
        owner.is_null() || front.contains(&process_of(owner))
    }

    /// The clipboard, open until dropped. `None` when another program holds it for long.
    struct Open;

    impl Open {
        fn new() -> Option<Open> {
            for _ in 0..20 {
                // SAFETY: plain call. Without a window: then the clipboard has no owner once
                // emptied, and nothing is ever sent to this thread for it.
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Some(Open);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: the clipboard was opened by `Open::new`.
            unsafe { CloseClipboard() };
        }
    }

    fn format_name(format: u32) -> String {
        if format < 0xC000 {
            return String::new();
        }
        let mut buf = [0u16; 256];
        // SAFETY: the pointer and the length come from the same buffer.
        let n = unsafe { GetClipboardFormatNameW(format, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// The bytes behind a memory handle, unless there are more than `room`.
    ///
    /// # Safety
    /// The clipboard is open and `h` came from it.
    unsafe fn bytes(h: HANDLE, room: usize) -> Option<Vec<u8>> {
        // SAFETY: as the caller promises; a handle that is not memory gives a size of 0.
        unsafe {
            let size = GlobalSize(h);
            if size == 0 || size > room {
                return None;
            }
            let p = GlobalLock(h) as *const u8;
            if p.is_null() {
                return None;
            }
            let out = std::slice::from_raw_parts(p, size).to_vec();
            GlobalUnlock(h);
            Some(out)
        }
    }

    /// Memory the clipboard can take, holding `data`.
    fn global(data: &[u8]) -> HGLOBAL {
        // SAFETY: the memory is `data.len()` bytes long (at least 1) and locked while written.
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
            if h.is_null() {
                return h;
            }
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                GlobalFree(h);
                return std::ptr::null_mut();
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            GlobalUnlock(h);
            h
        }
    }

    /// `CF_UNICODETEXT`'s bytes as text, up to its end mark.
    fn utf16(data: &[u8]) -> String {
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .take_while(|&u| u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    }

    /// The clipboard's text, the clipboard being open.
    fn text_now() -> Option<String> {
        // SAFETY: the clipboard is open; the handle is the clipboard's.
        unsafe {
            let h = GetClipboardData(cf::UNICODETEXT);
            if h.is_null() {
                return None;
            }
            bytes(h, MOST).map(|b| utf16(&b))
        }
    }

    enum Data {
        Memory(Vec<u8>),
        /// A copy of an enhanced metafile, deleted unless the clipboard has taken it.
        Metafile(HANDLE),
    }

    /// Everything the clipboard held, to put back.
    struct Saved {
        formats: Vec<(u32, Data)>,
    }

    impl Drop for Saved {
        fn drop(&mut self) {
            for (_, d) in &self.formats {
                if let Data::Metafile(h) = d
                    && !h.is_null()
                {
                    // SAFETY: a copy made by `Saved::take` that the clipboard did not take.
                    unsafe { DeleteEnhMetaFile(*h) };
                }
            }
        }
    }

    impl Saved {
        /// Reads every format the clipboard holds. Asking for a format an application only
        /// promised (delayed rendering) makes it render it now, while it still can.
        fn take() -> Option<Saved> {
            let _open = Open::new()?;
            let mut formats = Vec::new();
            let mut room = MOST;
            let mut f = 0;
            loop {
                // SAFETY: the clipboard is open.
                f = unsafe { EnumClipboardFormats(f) };
                if f == 0 {
                    break;
                }
                if !kept(f, &format_name(f)) {
                    continue;
                }
                // SAFETY: the clipboard is open; the handle is used before it closes.
                unsafe {
                    let h = GetClipboardData(f);
                    if h.is_null() {
                        continue;
                    }
                    if f == cf::ENHMETAFILE {
                        let copy = CopyEnhMetaFileW(h, std::ptr::null());
                        if !copy.is_null() {
                            formats.push((f, Data::Metafile(copy)));
                        }
                    } else if let Some(b) = bytes(h, room) {
                        room -= b.len();
                        formats.push((f, Data::Memory(b)));
                    }
                }
            }
            Some(Saved { formats })
        }

        fn text(&self) -> Option<String> {
            self.formats.iter().find_map(|(f, d)| match d {
                Data::Memory(b) if *f == cf::UNICODETEXT => Some(utf16(b)),
                _ => None,
            })
        }

        /// Puts it all back, the clipboard being open. It is marked to stay out of the
        /// clipboard history (Win+V), where it is already.
        fn put_back(&mut self) -> bool {
            // SAFETY: the clipboard is open. Memory the clipboard takes is its own; memory it
            // refuses is freed here.
            unsafe {
                if EmptyClipboard() == 0 {
                    return false;
                }
                for (f, d) in &mut self.formats {
                    match d {
                        Data::Memory(b) => {
                            let h = global(b);
                            if !h.is_null() && SetClipboardData(*f, h).is_null() {
                                GlobalFree(h);
                            }
                        }
                        Data::Metafile(h) => {
                            if !SetClipboardData(*f, *h).is_null() {
                                *h = std::ptr::null_mut();
                            }
                        }
                    }
                }
                if !self.formats.is_empty() {
                    let name: Vec<u16> = "CanIncludeInClipboardHistory\0".encode_utf16().collect();
                    let f = RegisterClipboardFormatW(name.as_ptr());
                    if f != 0 && !self.formats.iter().any(|(g, _)| *g == f) {
                        let h = global(&0u32.to_le_bytes());
                        if !h.is_null() && SetClipboardData(f, h).is_null() {
                            GlobalFree(h);
                        }
                    }
                }
            }
            true
        }
    }

    /// Whether the clipboard changes from `seq` within `wait`.
    fn changes(seq: u32, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if sequence() != seq {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Waits until the clipboard has been still for a moment: some applications set their
    /// formats in more than one go.
    fn settle() {
        let until = Instant::now() + Duration::from_millis(300);
        let mut seq = sequence();
        let mut still = Instant::now();
        while Instant::now() < until && still.elapsed() < Duration::from_millis(40) {
            std::thread::sleep(Duration::from_millis(10));
            let now = sequence();
            if now != seq {
                seq = now;
                still = Instant::now();
            }
        }
    }

    /// The application in front copied: its text is read and the clipboard put back in one go,
    /// so that nothing can come in between. A change some other program made (a clipboard
    /// manager, a copy elsewhere) is left alone: `None`.
    fn take_copy(saved: &mut Saved, front: &[u32]) -> Option<(Option<String>, bool)> {
        settle();
        let _open = Open::new()?;
        if !from_front(front) {
            return None;
        }
        let text = text_now();
        Some((text, saved.put_back()))
    }

    /// The keys of the shortcut are still down when the press arrives, so they are waited
    /// out: the copy must not be Ctrl+Alt+C.
    fn let_keys_go() {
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
    }

    /// One press: copies what is selected in the application in front, puts the clipboard
    /// back and tells the window.
    ///
    /// Not tried first: UI Automation's selection (`TextPattern::GetSelection`), which would
    /// need no copy at all. It is COM, which `windows-sys` does not bind (only the `windows`
    /// crate does), and many applications (Chromium and Electron without accessibility on,
    /// most terminals, games) do not answer it, so the copy would still be needed.
    fn press(on_press: &dyn Fn(Grab)) {
        let nothing = |previous: Option<String>| Grab {
            text: None,
            previous,
            restored: false,
        };
        // SAFETY: plain call.
        let front = unsafe { GetForegroundWindow() };
        // Ctrl+C in a console with nothing selected stops the running command.
        if is_terminal(&class_of(front)) {
            return on_press(nothing(None));
        }
        let_keys_go();
        // A clipboard that cannot be read cannot be put back: no copy then.
        let Some(mut saved) = Saved::take() else {
            return on_press(nothing(None));
        };
        let previous = saved.text();
        let seq = sequence();
        let front = processes(front);
        send(&[
            key(VK_CONTROL, false),
            key(KEY_C, false),
            key(KEY_C, true),
            key(VK_CONTROL, true),
        ]);
        if changes(seq, COPY_WAIT) {
            let grab = match take_copy(&mut saved, &front) {
                Some((text, restored)) => Grab {
                    text,
                    previous,
                    restored,
                },
                None => nothing(previous),
            };
            return on_press(grab);
        }
        // Nothing yet: the window comes forward now, and a copy that comes late is still
        // put back.
        on_press(nothing(previous));
        if changes(seq, LATE_WAIT) {
            let _ = take_copy(&mut saved, &front);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn the_seen_text_is_what_the_clipboard_holds_afterwards() {
        assert_eq!(seen("kalem", Some("eski".into()), true), "eski");
        // Put back, but it held no text (an image, files): the word is not new text either.
        assert_eq!(seen("kalem", None, true), "kalem");
        // Not put back: the copied word is still on the clipboard.
        assert_eq!(seen("kalem", Some("eski".into()), false), "kalem");
    }

    #[test]
    fn a_word_loses_its_punctuation() {
        assert_eq!(pick("  kalem, ", none), Picked::Word("kalem".into()));
        assert_eq!(pick("«ağaç»", none), Picked::Word("ağaç".into()));
        assert_eq!(
            pick("\"İstanbul\"\r\n", none),
            Picked::Word("İstanbul".into())
        );
    }

    #[test]
    fn a_suffix_after_an_apostrophe_is_dropped() {
        assert_eq!(pick("Ankara'da", none), Picked::Word("Ankara".into()));
        assert_eq!(pick("Kaan’ın.", none), Picked::Word("Kaan".into()));
        // A word the dictionary has with its apostrophe keeps it.
        let known = |w: &str| w.eq_ignore_ascii_case("kur'an");
        assert_eq!(pick("Kur'an", known), Picked::Word("Kur'an".into()));
        assert_eq!(pick("Kur’an", known), Picked::Word("Kur'an".into()));
        assert_eq!(pick("Kur'an'da", known), Picked::Word("Kur'an'da".into()));
        assert_eq!(pick("TDK'nın", none), Picked::Word("TDK".into()));
        // Not only letters after it: kept whole.
        assert_eq!(pick("a'b2c", none), Picked::Word("a'b2c".into()));
    }

    #[test]
    fn more_than_a_word_is_a_text_to_check() {
        assert_eq!(
            pick(" iki kelime ", none),
            Picked::Text("iki kelime".into())
        );
        assert_eq!(pick("bir\niki", none), Picked::Text("bir\niki".into()));
    }

    #[test]
    fn nothing_usable_is_nothing() {
        assert_eq!(pick("", none), Picked::Nothing);
        assert_eq!(pick("   ", none), Picked::Nothing);
        assert_eq!(pick("...", none), Picked::Nothing);
        assert_eq!(pick("123", none), Picked::Nothing);
        assert_eq!(pick(&"a ".repeat(3000), none), Picked::Nothing);
    }

    #[test]
    fn consoles_and_terminals_get_no_copy() {
        assert!(is_terminal("ConsoleWindowClass"));
        assert!(is_terminal("CASCADIA_HOSTING_WINDOW_CLASS"));
        assert!(is_terminal("mintty"));
        assert!(!is_terminal("Chrome_WidgetWin_1"));
        assert!(!is_terminal("OpusApp")); // Word
    }

    #[test]
    fn memory_formats_are_kept_and_handles_left_to_the_system() {
        for f in [1, 7, 8, 13, 14, 15, 16, 17] {
            assert!(kept(f, ""), "{f}");
        }
        for f in [2, 3, 9, 0x80, 0x82, 0x200, 0x300, 0x3FF] {
            assert!(!kept(f, ""), "{f}");
        }
        assert!(kept(0xC0A1, "HTML Format"));
        assert!(kept(0xC0A2, "Rich Text Format"));
        assert!(!kept(0xC0A3, "Ole Private Data"));
        assert!(!kept(0xC0A4, "DataObject"));
    }
}
