//! Matching `Accept-Language` and locale names to the loaded catalogs.

use laravel_rust_gettext::{Catalog, Catalogs, Gettext};

fn gettext(locales: &[&str], default: &str) -> Gettext {
    let mut catalogs = Catalogs::new();
    for locale in locales {
        catalogs.add(*locale, Catalog::new());
    }
    Gettext::new(catalogs, default)
}

#[test]
fn q_values_order_the_ranges() {
    let gettext = gettext(&["de_DE", "fr_FR"], "en_US");

    assert_eq!(gettext.negotiate("fr;q=0.4, de;q=0.9"), Some("de_DE"));
    assert_eq!(
        gettext.negotiate("fr;q=0.4, de;q=0.9, en;q=1.0"),
        Some("en_US")
    );
    assert_eq!(
        gettext.negotiate("de;q=0, fr;q=0.1"),
        Some("fr_FR"),
        "q=0 means not wanted"
    );
    assert_eq!(
        gettext.negotiate("fr, de"),
        Some("fr_FR"),
        "equal q keeps the header's order"
    );
    assert_eq!(
        gettext.negotiate("de;q=2, fr;q=0.5"),
        Some("fr_FR"),
        "an invalid q is ignored"
    );
}

#[test]
fn a_language_or_tag_finds_the_catalog_folder() {
    let gettext = gettext(&["de_DE", "pt_BR", "pt_PT"], "en_US");

    assert_eq!(gettext.negotiate("de"), Some("de_DE"));
    assert_eq!(gettext.negotiate("de-DE"), Some("de_DE"));
    assert_eq!(gettext.negotiate("DE_de"), Some("de_DE"));
    assert_eq!(
        gettext.negotiate("de-AT"),
        Some("de_DE"),
        "same language, other region"
    );
    assert_eq!(
        gettext.negotiate("pt-PT, pt;q=0.8"),
        Some("pt_PT"),
        "the exact region first"
    );
    assert_eq!(gettext.negotiate("pt-BR"), Some("pt_BR"));
    assert_eq!(gettext.find_locale("de_DE.UTF-8"), Some("de_DE"));
}

#[test]
fn an_exact_match_later_in_the_header_beats_a_guess() {
    let gettext = gettext(&["de_AT", "de_CH", "de_DE"], "en_US");

    assert_eq!(gettext.negotiate("de-LU, de-CH;q=0.5"), Some("de_CH"));
    assert_eq!(
        gettext.negotiate("de"),
        Some("de_AT"),
        "without a hint, the first in sorted order"
    );
}

#[test]
fn unknown_languages_fall_back_to_the_default() {
    let gettext = gettext(&["de_DE"], "en_US");

    assert_eq!(gettext.negotiate("ja, zh;q=0.8"), None);
    assert_eq!(gettext.negotiate("*"), None);
    assert_eq!(gettext.negotiate(""), None);
    assert_eq!(gettext.scope("ja").locale(), "en_US");
    assert_eq!(
        gettext.negotiate("en-GB"),
        Some("en_US"),
        "the default is on offer without a catalog"
    );
}

#[test]
fn the_default_wins_among_its_language() {
    let gettext = gettext(&["en_GB", "en_US"], "en_US");

    assert_eq!(gettext.negotiate("en"), Some("en_US"));
    assert_eq!(gettext.negotiate("en-AU"), Some("en_US"));
    assert_eq!(gettext.negotiate("en-GB"), Some("en_GB"));
}
