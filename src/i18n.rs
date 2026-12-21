//! Only UI literals are localized. Profile names, paths and recorded text are data.
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}
static RUSSIAN: AtomicBool = AtomicBool::new(false);
pub fn set(language: Language) {
    RUSSIAN.store(language == Language::Russian, Ordering::Relaxed);
}
pub fn russian() -> bool {
    RUSSIAN.load(Ordering::Relaxed)
}
macro_rules! tr {
    ($en:literal,$ru:literal $(,)?) => {
        if $crate::i18n::russian() {
            $ru
        } else {
            $en
        }
    };
}
macro_rules! tr_format{
    ($en:literal,$ru:literal $(,$arg:expr)* $(,)?)=>{
        if $crate::i18n::russian(){format!($ru,$($arg),*)}else{format!($en,$($arg),*)}
    };
}
