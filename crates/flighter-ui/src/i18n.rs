//! Runtime language selection for the UI: selects the Slint bundled
//! translation and provides the English/Chinese switch for strings that are
//! composed in Rust.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use flighter_core::config::UiLanguage;

static ENGLISH: AtomicBool = AtomicBool::new(false);
static APPLIED: AtomicU8 = AtomicU8::new(u8::MAX);

/// True when the active UI language is English.
pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Translate a Rust-side literal according to the active UI language.
pub fn t(zh: &'static str, en: &'static str) -> String {
    if is_english() {
        en.to_string()
    } else {
        zh.to_string()
    }
}

/// Resolve a configured language preference against the system UI language.
pub fn resolve(pref: UiLanguage) -> UiLanguage {
    match pref {
        UiLanguage::System => {
            if flighter_win::system_language_is_english() {
                UiLanguage::EnUs
            } else {
                UiLanguage::ZhCn
            }
        }
        other => other,
    }
}

/// Apply a language preference: set the Rust-side language flag and select the
/// matching Slint bundled translation (the `en_US` bundle or the Chinese source).
pub fn apply(pref: UiLanguage) {
    let resolved = resolve(pref);
    let code = u8::from(matches!(resolved, UiLanguage::EnUs));
    ENGLISH.store(code == 1, Ordering::Relaxed);
    if APPLIED.swap(code, Ordering::Relaxed) != code {
        let _ = if code == 1 {
            slint::select_bundled_translation("en_US")
        } else {
            slint::select_bundled_translation("")
        };
    }
}
