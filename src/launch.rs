//! The launch options, read the same way at start and when a second launch hands its command line
//! to the window that is already open ([`crate::instance`]).

use crate::app::Tab;
use crate::lang::Lang;
use crate::theme::Mode;

/// What a command line asks for: `--demo` (settings untouched), `--demo-switch`,
/// `--demo-lookup-key` (with `--demo`: the Ctrl+Alt+K shortcut on), `--word W`,
/// `--tab lookup|check|pinned|reverse|database`, `--check TEXT`, `--search Q`, `--reverse
/// DESCRIPTION`, `--theme system|light|dark`, `--lang tr|en`, `--full`, `--compact`, `--scroll
/// PIXELS`, `--demo-action scope:<dict id>` (that dictionary's own page, switched on for the
/// run), `open-<dict id>` (its row open under the entry, scrolled into view) or `model-card` (the
/// meaning model's card in Settings), and
/// `--update-failed` (added by the Windows setup when an update did not finish), and `--tray`
/// (the start-at-sign-in entry's: the window starts hidden in the tray). Anything else is
/// ignored.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub demo: bool,
    pub demo_switch: bool,
    pub demo_ozel: bool,
    pub demo_ozel_pending: bool,
    pub demo_ozel_progress: bool,
    /// With `--demo`: the lookup shortcut is on for this run (it is never saved).
    pub demo_lookup_key: bool,
    pub demo_shot: Option<std::path::PathBuf>,
    pub demo_action: Option<String>,
    pub lang: Option<Lang>,
    pub theme: Option<Mode>,
    /// `--full` or `--compact`; with both, compact.
    pub full: Option<bool>,
    pub word: Option<String>,
    /// The text to check, with a literal `\n` already made a line break.
    pub check: Option<String>,
    pub tab: Option<Tab>,
    pub search: Option<String>,
    /// A description for the reverse search (`--reverse`), which shows its tab.
    pub reverse: Option<String>,
    /// How far down the page of the tab shown is scrolled, in pixels (for screenshots).
    pub scroll: Option<u32>,
    /// The setup program that was started for an update did not finish.
    pub update_failed: bool,
    /// Start hidden in the tray (the start-at-sign-in entry, [`crate::autostart::TRAY_ARG`]).
    /// Where there is no tray, or the window cannot be hidden, it opens as usual.
    pub tray: bool,
}

impl Launch {
    /// Reads the arguments after the program's name. An option's value is whatever follows its
    /// first appearance.
    pub fn parse(args: &[String]) -> Launch {
        let arg = |k: &str| {
            args.iter()
                .position(|a| a == k)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let has = |k: &str| args.iter().any(|a| a == k);
        Launch {
            demo: has("--demo"),
            demo_switch: has("--demo-switch"),
            demo_ozel: has("--demo-ozel"),
            demo_ozel_pending: has("--demo-ozel-pending"),
            demo_ozel_progress: has("--demo-ozel-progress"),
            demo_lookup_key: has("--demo-lookup-key"),
            demo_shot: arg("--demo-shot").map(Into::into),
            demo_action: arg("--demo-action"),
            lang: arg("--lang").map(|l| Lang::from_key(&l)),
            theme: arg("--theme").map(|t| Mode::from_key(&t)),
            full: if has("--compact") {
                Some(false)
            } else {
                has("--full").then_some(true)
            },
            word: arg("--word"),
            // A literal `\n` on the command line is a line break.
            check: arg("--check").map(|t| t.replace("\\n", "\n")),
            tab: arg("--tab").map(|t| match t.as_str() {
                "check" => Tab::Check,
                "pinned" => Tab::Pinned,
                "reverse" => Tab::Reverse,
                "database" | "settings" => Tab::Database,
                _ => Tab::Lookup,
            }),
            search: arg("--search"),
            reverse: arg("--reverse"),
            scroll: arg("--scroll")
                .and_then(|v| v.parse::<f32>().ok())
                .map(|y| y.max(0.0) as u32),
            update_failed: has("--update-failed"),
            tray: has(crate::autostart::TRAY_ARG),
        }
    }

    /// The same without the demo options (`--demo` and what it enables, `--demo-shot`,
    /// `--demo-action`): a second launch hands its command line to the window already open,
    /// which must not take a screenshot, act, or change its settings for it.
    pub fn without_demo(self) -> Launch {
        Launch {
            demo: false,
            demo_switch: false,
            demo_ozel: false,
            demo_ozel_pending: false,
            demo_ozel_progress: false,
            demo_lookup_key: false,
            demo_shot: None,
            demo_action: None,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        Launch::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn no_arguments_ask_for_nothing() {
        assert_eq!(parse(&[]), Launch::default());
    }

    #[test]
    fn every_option_is_read() {
        let l = parse(&[
            "--demo",
            "--demo-switch",
            "--demo-lookup-key",
            "--lang",
            "en",
            "--theme",
            "dark",
            "--full",
            "--word",
            "kalem",
            "--check",
            "bir\\niki",
            "--tab",
            "settings",
            "--search",
            "ka",
            "--scroll",
            "380",
            "--update-failed",
            "--tray",
        ]);
        assert!(l.demo && l.demo_switch && l.demo_lookup_key);
        assert_eq!(l.lang, Some(Lang::En));
        assert_eq!(l.theme, Some(Mode::Dark));
        assert_eq!(l.full, Some(true));
        assert_eq!(l.word.as_deref(), Some("kalem"));
        assert_eq!(l.check.as_deref(), Some("bir\niki"));
        assert_eq!(l.tab, Some(Tab::Database));
        assert_eq!(l.search.as_deref(), Some("ka"));
        assert_eq!(l.scroll, Some(380));
        assert!(l.update_failed);
        assert!(l.tray);
    }

    #[test]
    fn compact_wins_over_full_and_a_missing_value_is_nothing() {
        assert_eq!(parse(&["--compact", "--full"]).full, Some(false));
        assert_eq!(parse(&["--word"]).word, None);
        assert_eq!(parse(&["--tab", "nonsense"]).tab, Some(Tab::Lookup));
    }

    #[test]
    fn a_hand_over_has_no_demo() {
        let l = parse(&[
            "--demo",
            "--demo-lookup-key",
            "--demo-ozel",
            "--demo-shot",
            "a.png",
            "--demo-action",
            "open-x",
            "--word",
            "kalem",
        ])
        .without_demo();
        assert_eq!(
            l,
            Launch {
                word: Some("kalem".into()),
                ..Launch::default()
            }
        );
        assert_eq!(parse(&["--demo"]).without_demo(), Launch::default());
    }
}
