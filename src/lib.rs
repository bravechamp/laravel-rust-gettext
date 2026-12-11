//! Gettext `.mo` catalogs for [Laravel for Rust](https://crates.io/crates/laravel-rust)
//! applications whose translations are keyed by their source text (`msgid`), such as an app
//! migrating PHP gettext catalogs.
//!
//! - [`Catalogs::load`] reads `<root>/<locale>/LC_MESSAGES/*.mo`, laying later files over earlier
//!   ones, and [`Catalog::parse`] reads one `.mo` file.
//! - Each locale's own `Plural-Forms` header chooses plural forms; see [`PluralForms`].
//! - [`gettext`], [`ngettext`], [`pgettext`] and [`npgettext`] translate into the current
//!   locale; [`Catalogs`] has the same lookups for a locale you name.
//! - [`__`], [`_n`], [`_p`] and [`_np`] also fill PHP `sprintf` placeholders with [`sprintf`].
//! - The [`SetLocale`] middleware chooses each request's locale; [`Gettext::with_locale`] runs
//!   other work, such as a queued job, in a locale you choose.
//! - The [`GettextServiceProvider`] loads the catalogs at startup and adds the `__`, `_n`, `_p`,
//!   `_np` and `locale` functions to `MiniJinja` views.
//!
//! ```
//! use laravel_rust_gettext::{Catalog, Catalogs, Gettext, __, gettext};
//!
//! # async fn example() -> Result<(), laravel_rust_gettext::Error> {
//! # let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/locale/fr_FR/LC_MESSAGES/messages.mo")).unwrap();
//! let mut catalogs = Catalogs::new();
//! catalogs.add("fr_FR", Catalog::parse(&bytes)?);
//! let translations = Gettext::new(catalogs, "en_US");
//!
//! let greeting = translations
//!     .with_locale("fr", async { __("Hello %s", ["Ada"]) })
//!     .await;
//!
//! assert_eq!(greeting, "Bonjour Ada");
//! assert_eq!(gettext("Settings"), "Settings", "outside a scope nothing is translated");
//! # Ok(())
//! # }
//! # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(example()).unwrap();
//! ```
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    missing_debug_implementations,
    clippy::missing_errors_doc
)]

mod catalog;
mod error;
mod format;
mod locale;
mod middleware;
mod plural;
mod provider;
mod scope;
#[cfg(feature = "minijinja")]
mod view;

pub use catalog::{Catalog, Catalogs};
pub use error::{Error, ErrorKind};
pub use format::{Arg, Args, sprintf};
pub use locale::bcp47_tag;
pub use middleware::{LocaleFuture, SetLocale};
pub use plural::PluralForms;
pub use provider::{GettextConfig, GettextServiceProvider};
pub use scope::{
    __, _n, _np, _p, Gettext, LocaleScope, current_locale, current_locale_tag, gettext, ngettext,
    npgettext, pgettext,
};
