//! Loading `.mo` catalogs and looking messages up.
//!
//! The `.mo` fixtures are compiled from the `.po` files next to them. After editing a `.po` file,
//! regenerate them with:
//!
//! ```sh
//! for po in tests/fixtures/locale/*/LC_MESSAGES/*.po; do msgfmt -o "${po%.po}.mo" "$po"; done
//! ```

use std::path::PathBuf;

use laravel_rust_gettext::{
    __, _n, _np, _p, Catalog, Catalogs, ErrorKind, Gettext, gettext, ngettext, npgettext, pgettext,
};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn catalogs() -> Catalogs {
    Catalogs::load(fixtures().join("locale")).unwrap()
}

/// A `.mo` file with these `(original, translation)` pairs, in either byte order.
fn mo(entries: &[(&str, &str)], big_endian: bool) -> Vec<u8> {
    let word = |value: usize| {
        let value = u32::try_from(value).unwrap();
        if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    };
    let count = entries.len();
    let originals = 28;
    let translations = originals + count * 8;
    let mut strings = Vec::new();
    let mut tables = (Vec::new(), Vec::new());
    let strings_start = translations + count * 8;
    for (original, translation) in entries {
        for (text, table) in [(original, &mut tables.0), (translation, &mut tables.1)] {
            table.extend(word(text.len()));
            table.extend(word(strings_start + strings.len()));
            strings.extend(text.as_bytes());
            strings.push(0);
        }
    }

    let mut bytes = Vec::new();
    bytes.extend(word(0x9504_12de));
    bytes.extend(word(0));
    bytes.extend(word(count));
    bytes.extend(word(originals));
    bytes.extend(word(translations));
    bytes.extend(word(0));
    bytes.extend(word(0));
    bytes.extend(tables.0);
    bytes.extend(tables.1);
    bytes.extend(strings);
    bytes
}

const UTF8: &str = "Content-Type: text/plain; charset=UTF-8\n";

#[test]
fn later_files_override_single_keys_in_file_name_order() {
    let catalogs = catalogs();

    // aa-early.mo, then messages.mo, then zz-site-custom.mo.
    assert_eq!(
        catalogs.gettext("de_DE", "Cancel"),
        "Verwerfen",
        "zz-site-custom rewords it"
    );
    assert_eq!(
        catalogs.gettext("de_DE", "Save"),
        "Speichern",
        "messages comes after aa-early"
    );
    assert_eq!(
        catalogs.gettext("de_DE", "Settings"),
        "Einstellungen",
        "untouched keys stay"
    );
    assert_eq!(
        catalogs.gettext("de_DE", "Only in the early file"),
        "Nur in der frühen Datei",
        "keys only an earlier file has stay"
    );
}

#[test]
fn the_first_file_that_declares_plural_forms_decides_them() {
    let catalogs = catalogs();
    let german = catalogs.get("de_DE").unwrap();

    // messages.mo says `n != 1`; zz-site-custom.mo, loaded later, says three forms.
    assert_eq!(german.plural_forms().unwrap().nplurals(), 2);
    assert_eq!(
        catalogs.ngettext("de_DE", "%d file", "%d files", 5),
        "%d Dateien"
    );
}

#[test]
fn locales_are_the_folders() {
    let locales: Vec<_> = catalogs().locales().map(str::to_owned).collect();
    assert_eq!(locales, ["ar", "ar_SA", "cs_CZ", "de_DE", "fr_FR", "lv_LV"]);
}

#[test]
fn contexts_are_separate_messages() {
    let catalogs = catalogs();

    assert_eq!(catalogs.gettext("de_DE", "Open"), "Offen");
    assert_eq!(catalogs.pgettext("de_DE", "verb", "Open"), "Öffnen");
    assert_eq!(
        catalogs.pgettext("de_DE", "menu", "Open"),
        "Open",
        "an unknown context is missing"
    );
    assert_eq!(
        catalogs.npgettext("de_DE", "inbox", "%d message", "%d messages", 1),
        "%d Nachricht im Posteingang"
    );
    assert_eq!(
        catalogs.npgettext("de_DE", "inbox", "%d message", "%d messages", 4),
        "%d Nachrichten im Posteingang"
    );
    assert_eq!(
        catalogs.ngettext("de_DE", "%d message", "%d messages", 4),
        "%d messages",
        "without the context"
    );
}

fn forms(catalogs: &Catalogs, locale: &str, counts: &[u64]) -> Vec<String> {
    counts
        .iter()
        .map(|n| {
            catalogs
                .ngettext(locale, "%d file", "%d files", *n)
                .replace("%d", &n.to_string())
        })
        .collect()
}

#[test]
fn czech_has_three_forms() {
    assert_eq!(
        forms(&catalogs(), "cs_CZ", &[1, 2, 4, 5, 0, 22]),
        [
            "1 soubor",
            "2 soubory",
            "4 soubory",
            "5 souborů",
            "0 souborů",
            "22 souborů"
        ]
    );
}

#[test]
fn latvian_uses_its_gettext_order() {
    assert_eq!(
        forms(&catalogs(), "lv_LV", &[1, 21, 11, 2, 0, 111, 101]),
        [
            "1 datne",
            "21 datne",
            "11 datnes",
            "2 datnes",
            "0 datņu",
            "111 datnes",
            "101 datne"
        ]
    );
}

#[test]
fn french_counts_zero_as_singular() {
    assert_eq!(
        forms(&catalogs(), "fr_FR", &[0, 1, 2]),
        ["0 fichier", "1 fichier", "2 fichiers"]
    );
}

#[test]
fn arabic_has_six_forms() {
    assert_eq!(
        forms(
            &catalogs(),
            "ar_SA",
            &[0, 1, 2, 3, 10, 11, 99, 100, 102, 103]
        ),
        [
            "لا ملفات",
            "ملف واحد",
            "ملفان",
            "3 ملفات",
            "10 ملفات",
            "11 ملفًا",
            "99 ملفًا",
            "100 ملف",
            "102 ملف",
            "103 ملفات"
        ]
    );
}

#[test]
fn the_header_wins_over_what_the_language_usually_has() {
    // `ar` declares two forms, so it gets two, not Arabic's usual six.
    assert_eq!(
        forms(&catalogs(), "ar", &[0, 1, 2, 11]),
        ["ملفات 0", "ملف 1", "ملفات 2", "ملفات 11"]
    );
}

#[test]
fn missing_messages_and_locales_fall_back_to_the_msgid() {
    let catalogs = catalogs();

    assert_eq!(
        catalogs.gettext("de_DE", "Not translated"),
        "Not translated"
    );
    assert_eq!(
        catalogs.ngettext("de_DE", "%d apple", "%d apples", 1),
        "%d apple"
    );
    assert_eq!(
        catalogs.ngettext("de_DE", "%d apple", "%d apples", 0),
        "%d apples"
    );
    assert_eq!(
        catalogs.gettext("it_IT", "Settings"),
        "Settings",
        "a locale without a catalog"
    );
    assert_eq!(
        catalogs.ngettext("it_IT", "%d file", "%d files", 1),
        "%d file"
    );
    assert_eq!(
        catalogs.ngettext("it_IT", "%d file", "%d files", 2),
        "%d files"
    );
}

#[test]
fn empty_translations_count_as_missing() {
    let bytes = mo(
        &[
            (
                "",
                &*format!("{UTF8}Plural-Forms: nplurals=3; plural=n==1 ? 0 : n==2 ? 1 : 2;\n"),
            ),
            ("Empty", ""),
            ("%d day\0%d days", "%d den\0\0%d dnů"),
            ("menu\u{4}Quit", ""),
        ],
        false,
    );
    let catalog = Catalog::parse(&bytes).unwrap();

    assert_eq!(catalog.gettext("Empty"), "Empty");
    assert_eq!(catalog.pgettext("menu", "Quit"), "Quit");
    assert_eq!(catalog.ngettext("%d day", "%d days", 1), "%d den");
    assert_eq!(
        catalog.ngettext("%d day", "%d days", 2),
        "%d days",
        "an empty form falls back too"
    );
    assert_eq!(catalog.ngettext("%d day", "%d days", 5), "%d dnů");
    assert_eq!(catalog.len(), 1, "empty messages are not kept");
}

#[test]
fn an_empty_translation_in_a_later_file_does_not_erase_an_earlier_one() {
    let mut catalog = Catalog::parse(&mo(&[("Save", "Speichern")], false)).unwrap();
    catalog.overlay(Catalog::parse(&mo(&[("Save", "")], false)).unwrap());

    assert_eq!(catalog.gettext("Save"), "Speichern");
}

#[test]
fn big_endian_files_read_the_same() {
    let header = format!("{UTF8}Plural-Forms: nplurals=2; plural=n>1;\n");
    let entries = [
        ("", header.as_str()),
        ("Hello", "Bonjour"),
        ("%d file\0%d files", "%d fichier\0%d fichiers"),
        ("verb\u{4}Open", "Ouvrir"),
    ];
    for big_endian in [false, true] {
        let catalog = Catalog::parse(&mo(&entries, big_endian)).unwrap();

        assert_eq!(catalog.gettext("Hello"), "Bonjour");
        assert_eq!(catalog.ngettext("%d file", "%d files", 0), "%d fichier");
        assert_eq!(catalog.ngettext("%d file", "%d files", 2), "%d fichiers");
        assert_eq!(catalog.pgettext("verb", "Open"), "Ouvrir");
    }
}

#[test]
fn a_catalog_without_plural_forms_uses_n_not_one() {
    let catalog =
        Catalog::parse(&mo(&[("%d file\0%d files", "%d Datei\0%d Dateien")], false)).unwrap();

    assert!(catalog.plural_forms().is_none());
    assert_eq!(catalog.ngettext("%d file", "%d files", 0), "%d Dateien");
    assert_eq!(catalog.ngettext("%d file", "%d files", 1), "%d Datei");
}

#[test]
fn a_malformed_file_is_an_error_naming_it() {
    let error = Catalogs::load(fixtures().join("broken")).unwrap_err();
    let path = fixtures().join("broken/de_DE/LC_MESSAGES/messages.mo");

    assert!(matches!(error.kind(), ErrorKind::Malformed(_)), "{error:?}");
    assert_eq!(error.path(), Some(path.as_path()));
    assert!(
        error.to_string().starts_with(&path.display().to_string()),
        "{error}"
    );
}

#[test]
fn a_missing_directory_is_an_error() {
    let error = Catalogs::load(fixtures().join("nowhere")).unwrap_err();

    assert!(matches!(error.kind(), ErrorKind::NotADirectory));
    assert!(error.to_string().contains("nowhere"), "{error}");
}

#[test]
fn truncated_and_corrupt_bytes_are_errors_not_panics() {
    let good = mo(&[("", UTF8), ("Hello", "Hallo"), ("Bye", "Tschüss")], false);
    for length in 0..good.len() {
        // Every cut either fails cleanly or, once all strings are in, parses.
        let _ = Catalog::parse(&good[..length]);
    }
    assert!(
        Catalog::parse(&good[..good.len() - 3]).is_err(),
        "the last string is cut"
    );

    let mut huge_count = good.clone();
    huge_count[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Catalog::parse(&huge_count).unwrap_err().kind(),
        ErrorKind::Malformed(_)
    ));

    let mut wrong_offset = good.clone();
    wrong_offset[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Catalog::parse(&wrong_offset).is_err());

    let mut revision = good;
    revision[4..8].copy_from_slice(&0x0002_0000_u32.to_le_bytes());
    assert!(Catalog::parse(&revision).is_err());
}

#[test]
fn only_utf8_catalogs_are_accepted() {
    let latin1 = mo(
        &[
            ("", "Content-Type: text/plain; charset=ISO-8859-1\n"),
            ("Hello", "Hallo"),
        ],
        false,
    );
    let error = Catalog::parse(&latin1).unwrap_err();
    assert!(
        matches!(error.kind(), ErrorKind::Charset(charset) if charset == "ISO-8859-1"),
        "{error}"
    );
    assert!(error.to_string().contains("only UTF-8"), "{error}");

    let mut invalid = mo(&[("", UTF8), ("Hello", "Hallo")], false);
    let last = invalid.len() - 2;
    invalid[last] = 0xff;
    assert!(matches!(
        Catalog::parse(&invalid).unwrap_err().kind(),
        ErrorKind::Malformed(_)
    ));

    assert!(
        Catalog::parse(&mo(
            &[("", "Content-Type: text/plain; charset=utf8\n")],
            false
        ))
        .is_ok()
    );
    assert!(
        Catalog::parse(&mo(&[("Hello", "Hallo")], false)).is_ok(),
        "no header reads as UTF-8"
    );
}

#[test]
fn a_bad_plural_forms_header_is_an_error() {
    let bytes = mo(
        &[(
            "",
            &*format!("{UTF8}Plural-Forms: nplurals=2; plural=n +;\n"),
        )],
        false,
    );
    assert!(matches!(
        Catalog::parse(&bytes).unwrap_err().kind(),
        ErrorKind::PluralForms(_)
    ));
}

#[tokio::test]
async fn the_current_locale_drives_the_free_functions() {
    let translations = Gettext::new(catalogs(), "en_US");

    let (plain, formatted) = translations
        .with_locale("de-DE", async {
            (
                [
                    gettext("Settings"),
                    ngettext("%d file", "%d files", 3),
                    pgettext("verb", "Open"),
                    npgettext("inbox", "%d message", "%d messages", 1),
                ],
                [
                    __("Hello %s", ["Ada"]),
                    _n("%d file", "%d files", 3, [3]),
                    _p("verb", "Open", ()),
                    _np("inbox", "%d message", "%d messages", 2, [2]),
                    __(
                        "Welcome back, %1$s! You have %2$d new messages.",
                        ("Ada", 4),
                    ),
                ],
            )
        })
        .await;

    assert_eq!(
        plain,
        [
            "Einstellungen",
            "%d Dateien",
            "Öffnen",
            "%d Nachricht im Posteingang"
        ]
    );
    assert_eq!(
        formatted,
        [
            "Hallo Ada",
            "3 Dateien",
            "Öffnen",
            "2 Nachrichten im Posteingang",
            "4 neue Nachrichten warten auf dich, Ada!"
        ]
    );
    assert_eq!(gettext("Settings"), "Settings", "outside the scope again");
}

#[test]
fn an_unknown_locale_runs_in_the_default() {
    let translations = Gettext::new(catalogs(), "fr_FR");

    let (locale, tag, text) = translations.with_locale_sync("it_IT", || {
        (
            laravel_rust_gettext::current_locale(),
            laravel_rust_gettext::current_locale_tag(),
            gettext("Settings"),
        )
    });

    assert_eq!(locale.as_deref(), Some("fr_FR"));
    assert_eq!(tag.as_deref(), Some("fr-FR"));
    assert_eq!(text, "Paramètres");
}
