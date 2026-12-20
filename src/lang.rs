//! The interface language: Turkish by default, English as a choice on the Settings tab.
//! Every visible string is written as `tl("Türkçe", "English")` or `tf!("…{x}…", "…{x}…")`.

use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Tr,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Tr, Lang::En];

    pub fn key(self) -> &'static str {
        match self {
            Lang::Tr => "tr",
            Lang::En => "en",
        }
    }

    pub fn from_key(s: &str) -> Lang {
        if s == "en" { Lang::En } else { Lang::Tr }
    }

    pub fn index(self) -> usize {
        Lang::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }

    /// Each language's own name, so either can be found whatever is set.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Tr => "Türkçe",
            Lang::En => "English",
        }
    }
}

pub fn set(l: Lang) {
    EN.store(l == Lang::En, Ordering::Relaxed);
}

pub fn en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// The language [`hold`] has set, for as long as this lives.
#[cfg(test)]
pub(crate) struct Held(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for Held {
    fn drop(&mut self) {
        set(Lang::Tr);
    }
}

/// Sets the language for a test that reads the interface's words. The language is process-wide
/// and tests run side by side, so every such test holds this until it ends; Turkish is left.
#[cfg(test)]
pub(crate) fn hold(l: Lang) -> Held {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let held = Held(LOCK.lock().unwrap_or_else(|e| e.into_inner()));
    set(l);
    held
}

/// The string of the interface language.
pub fn tl(tr: &'static str, en_text: &'static str) -> &'static str {
    if en() { en_text } else { tr }
}

/// `format!` in the interface language.
#[macro_export]
macro_rules! tf {
    ($tr:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::lang::en() { format!($en $(, $a)*) } else { format!($tr $(, $a)*) }
    };
}

/// The question particle after `w`, by its last vowel: hala mı, hâlâ mı, bekâr mı, gün mü.
pub fn mi(w: &str) -> &'static str {
    let last = w
        .chars()
        .rev()
        .find(|c| "aâıeiîoöuüûAÂIİEOÖUÜ".contains(*c));
    match last
        .map(|c| crate::turkish::lower(&c.to_string()))
        .as_deref()
    {
        Some("e" | "i" | "î") => "mi",
        Some("o" | "u" | "û") => "mu",
        Some("ö" | "ü") => "mü",
        _ => "mı",
    }
}

/// A decimal number as the language writes it: 12,5 in Turkish, 12.5 in English.
pub fn decimal(x: f64, places: usize) -> String {
    let s = format!("{x:.places$}");
    if en() { s } else { s.replace('.', ",") }
}

/// A transport error for the screen. What the HTTP client says (a URL, "Connection Failed",
/// "os error 10060") is no sentence for a reader, so a failure to reach the server becomes a
/// short line, and so does a failure to write to the disk; any other message is kept as it is.
pub fn plain_error(e: &str) -> String {
    let low = e.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    // The same numbers say other things on other systems (112 is a host that is down on Linux).
    let (full, refused): (&[&str], &[&str]) = if cfg!(windows) {
        (
            &["(os error 112)", "(os error 39)"],
            &["(os error 5)", "(os error 32)", "(os error 33)"],
        )
    } else {
        (&["(os error 28)"], &["(os error 13)", "(os error 30)"])
    };
    if has(full) || has(&["no space", "disk full", "disk is full", "not enough space"]) {
        return tl("diskte yer kalmadı", "the disk is full").to_string();
    }
    if has(refused)
        || has(&[
            "could not be written",
            "permission denied",
            "access is denied",
        ])
    {
        return tl(
            "dosya yazılamadı ya da okunamadı",
            "a file could not be written or read",
        )
        .to_string();
    }
    let network = [
        "connection",
        "connect error",
        "os error",
        "timed out",
        "dns",
        "tls",
        "transport",
        "http://",
        "https://",
        "network",
    ]
    .iter()
    .any(|k| low.contains(k));
    if network {
        tl("sunucuya ulaşılamıyor", "the server cannot be reached").to_string()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_error_is_a_short_line_and_other_errors_are_kept() {
        let _lang = hold(Lang::Tr);
        let raw = "https://sozluk.gov.tr/gts?ara=x: Connection Failed: Connect error: A connection attempt failed (os error 10060)";
        assert_eq!(plain_error(raw), "sunucuya ulaşılamıyor");
        assert_eq!(plain_error("checksum mismatch"), "checksum mismatch");
        // The disk is not the server, though both say "os error".
        let said = |n: i32| std::io::Error::from_raw_os_error(n).to_string();
        let full = said(if cfg!(windows) { 112 } else { 28 });
        assert_eq!(
            plain_error(&format!("the file could not be written: {full}")),
            "diskte yer kalmadı"
        );
        assert_eq!(
            plain_error(&said(if cfg!(windows) { 5 } else { 13 })),
            "dosya yazılamadı ya da okunamadı"
        );
    }

    #[test]
    fn particle_follows_the_last_vowel() {
        assert_eq!(mi("hala"), "mı");
        assert_eq!(mi("hâlâ"), "mı");
        assert_eq!(mi("bekâr"), "mı");
        assert_eq!(mi("yeraltı"), "mı");
        assert_eq!(mi("yer altında"), "mı");
        assert_eq!(mi("hakim"), "mi");
        assert_eq!(mi("aşık"), "mı");
        assert_eq!(mi("Usul"), "mu");
        assert_eq!(mi("gün"), "mü");
    }
}
