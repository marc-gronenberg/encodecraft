use craft::i18n::{I18n, Lang};
use std::sync::{Arc, LazyLock};

include!(concat!(env!("OUT_DIR"), "/craft_i18n.rs"));

/// The app's catalogs. English is the source text, so it has none.
pub static I18N: LazyLock<Arc<I18n>> = LazyLock::new(|| {
    let (i18n, problems) = I18n::new(CRAFT_I18N, CRAFT_I18N_OFFERED);
    for problem in problems {
        log::warn!("translation catalog: {problem}");
    }
    Arc::new(i18n)
});

/// The language of the setting `code`; empty means the system's.
pub fn language(code: &str) -> Lang {
    if code.is_empty() { I18N.system_lang() } else { I18N.from_code(code).unwrap_or(Lang::EN) }
}
