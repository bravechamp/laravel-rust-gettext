//! The loaded catalogs with the default locale, and the locale of the work at hand.

use std::sync::Arc;

use crate::catalog::{Catalogs, untranslated};
use crate::format::{Arg, Args, sprintf};
use crate::locale::{self, bcp47_tag};

/// The loaded catalogs and the default locale: what the
/// [`GettextServiceProvider`](crate::GettextServiceProvider) registers as a service.
///
/// Cloning it is cheap. Take it in a handler or a job as `Inject<Gettext>`, or with
/// `laravel::resolve::<Gettext>()`.
///
/// The locales it offers are the loaded ones plus the default, which is offered even without a
/// catalog of its own, since untranslated `msgid`s are written in it.
#[derive(Clone, Debug)]
pub struct Gettext {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    catalogs: Catalogs,
    /// The loaded locales and the default, sorted.
    offered: Vec<String>,
    /// The default's index in `offered`.
    default: usize,
}

impl Gettext {
    /// Catalogs with a default locale, such as `en_US`.
    #[must_use]
    pub fn new(catalogs: Catalogs, default_locale: impl Into<String>) -> Self {
        let default_locale = default_locale.into();
        let mut offered: Vec<String> = catalogs.locales().map(str::to_owned).collect();
        let default = match offered.binary_search(&default_locale) {
            Ok(index) => index,
            Err(index) => {
                offered.insert(index, default_locale);
                index
            }
        };
        Self {
            inner: Arc::new(Inner {
                catalogs,
                offered,
                default,
            }),
        }
    }

    /// The catalogs, for lookups in a locale you name.
    #[must_use]
    pub fn catalogs(&self) -> &Catalogs {
        &self.inner.catalogs
    }

    /// The default locale's folder name, such as `en_US`.
    #[must_use]
    pub fn default_locale(&self) -> &str {
        &self.inner.offered[self.inner.default]
    }

    /// The locales on offer, by folder name, sorted: the loaded ones and the default.
    pub fn locales(&self) -> impl Iterator<Item = &str> {
        self.inner.offered.iter().map(String::as_str)
    }

    fn offered(&self) -> Vec<&str> {
        self.locales().collect()
    }

    fn index_of(&self, locale: &str) -> Option<usize> {
        self.inner
            .offered
            .iter()
            .position(|offered| offered == locale)
    }

    /// The locale on offer that best matches a tag or folder name such as `de`, `de-DE`, `de_DE`
    /// or `de-AT`.
    ///
    /// The same language and region wins. Otherwise a locale of the same language does: one in
    /// the script asked for, then one without a region (`de`), then the default locale, then the
    /// first in sorted order. `None` when no locale on offer has the language.
    #[must_use]
    pub fn find_locale(&self, tag: &str) -> Option<&str> {
        locale::find(&self.offered(), tag, self.default_locale(), &[])
    }

    /// The locale on offer that an `Accept-Language` header asks for most, or `None` when it
    /// names none of them.
    ///
    /// Ranges are tried by descending `q`, in header order when equal; `q=0` and `*` are
    /// ignored. Each range is matched as [`find_locale`](Self::find_locale) does, except that among
    /// several locales of its language, one that a later range names exactly comes first: for
    /// `de-CH, de-DE;q=0.9` with `de_AT` and `de_DE` on offer, `de_DE` wins.
    ///
    /// ```
    /// use laravel_rust_gettext::{Catalog, Catalogs, Gettext};
    ///
    /// let mut catalogs = Catalogs::new();
    /// catalogs.add("de_DE", Catalog::new());
    /// catalogs.add("fr_FR", Catalog::new());
    /// let gettext = Gettext::new(catalogs, "en_US");
    ///
    /// assert_eq!(gettext.negotiate("fr-CH, de;q=0.8"), Some("fr_FR"));
    /// assert_eq!(gettext.negotiate("it, de;q=0.5"), Some("de_DE"));
    /// assert_eq!(gettext.negotiate("en-GB"), Some("en_US"));
    /// assert_eq!(gettext.negotiate("it"), None);
    /// ```
    #[must_use]
    pub fn negotiate(&self, accept_language: &str) -> Option<&str> {
        locale::negotiate(&self.offered(), accept_language, self.default_locale())
    }

    /// A scope for a locale, matched with [`find_locale`](Self::find_locale), or for the default
    /// locale when none matches.
    #[must_use]
    pub fn scope(&self, locale: &str) -> LocaleScope {
        let index = self
            .find_locale(locale)
            .and_then(|found| self.index_of(found))
            .unwrap_or(self.inner.default);
        LocaleScope {
            gettext: self.clone(),
            locale: index,
        }
    }

    /// A scope for the default locale.
    #[must_use]
    pub fn default_scope(&self) -> LocaleScope {
        LocaleScope {
            gettext: self.clone(),
            locale: self.inner.default,
        }
    }

    /// Runs a future with `locale` as the current locale, such as a queued job sending a mail in
    /// its recipient's language. See [`scope`](Self::scope) for how `locale` is matched.
    ///
    /// ```
    /// # async fn send_reminder() {}
    /// # async fn example(gettext: laravel_rust_gettext::Gettext) {
    /// gettext.with_locale("de_DE", send_reminder()).await;
    /// # }
    /// ```
    pub async fn with_locale<F: Future>(&self, locale: &str, future: F) -> F::Output {
        self.scope(locale).run(future).await
    }

    /// Runs a closure with `locale` as the current locale; see [`with_locale`](Self::with_locale).
    pub fn with_locale_sync<R>(&self, locale: &str, f: impl FnOnce() -> R) -> R {
        self.scope(locale).run_sync(f)
    }
}

tokio::task_local! {
    static CURRENT: LocaleScope;
}

/// Catalogs and the locale chosen for them: the current locale while a future runs inside it.
///
/// The [`SetLocale`](crate::SetLocale) middleware runs the rest of each request inside one, so
/// [`gettext`], [`__`] and the template functions use the request's locale. Make one for other
/// work with [`Gettext::scope`].
///
/// A scope follows its task. A task you spawn does not inherit it, so capture it first:
///
/// ```
/// # use laravel_rust_gettext::LocaleScope;
/// # async fn example() {
/// let scope = LocaleScope::current();
/// let work = async { laravel_rust_gettext::gettext("Report ready") };
/// let handle = tokio::spawn(async move {
///     match scope {
///         Some(scope) => scope.run(work).await,
///         None => work.await,
///     }
/// });
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct LocaleScope {
    gettext: Gettext,
    locale: usize,
}

impl LocaleScope {
    /// The scope of the current task, or `None` outside one.
    #[must_use]
    pub fn current() -> Option<Self> {
        CURRENT.try_with(Clone::clone).ok()
    }

    /// Calls `f` with the current scope, if there is one, without cloning it.
    pub(crate) fn with_current<R>(f: impl FnOnce(&Self) -> R) -> Option<R> {
        CURRENT.try_with(f).ok()
    }

    /// The catalogs and default locale the scope belongs to.
    #[must_use]
    pub const fn handle(&self) -> &Gettext {
        &self.gettext
    }

    /// The locale's folder name, such as `de_DE`.
    #[must_use]
    pub fn locale(&self) -> &str {
        &self.gettext.inner.offered[self.locale]
    }

    /// The locale's BCP 47 tag, such as `de-DE`; see [`bcp47_tag`].
    #[must_use]
    pub fn tag(&self) -> String {
        bcp47_tag(self.locale())
    }

    /// Runs a future inside this scope.
    pub async fn run<F: Future>(self, future: F) -> F::Output {
        CURRENT.scope(self, future).await
    }

    /// Runs a closure inside this scope.
    pub fn run_sync<R>(self, f: impl FnOnce() -> R) -> R {
        CURRENT.sync_scope(self, f)
    }

    /// Translates `msgid` into this scope's locale.
    #[must_use]
    pub fn gettext<'a>(&'a self, msgid: &'a str) -> &'a str {
        self.gettext.catalogs().gettext(self.locale(), msgid)
    }

    /// The translation of `msgid` in this scope's locale, or `None` when the catalogs have none.
    pub(crate) fn translation<'a>(&'a self, msgid: &str) -> Option<&'a str> {
        self.gettext
            .catalogs()
            .get(self.locale())?
            .translation(None, msgid)
    }

    /// Translates a message with plural forms into this scope's locale.
    #[must_use]
    pub fn ngettext<'a>(&'a self, singular: &'a str, plural: &'a str, n: u64) -> &'a str {
        self.gettext
            .catalogs()
            .ngettext(self.locale(), singular, plural, n)
    }

    /// Translates `msgid` in a `msgctxt` into this scope's locale.
    #[must_use]
    pub fn pgettext<'a>(&'a self, context: &str, msgid: &'a str) -> &'a str {
        self.gettext
            .catalogs()
            .pgettext(self.locale(), context, msgid)
    }

    /// Translates a message with plural forms in a `msgctxt` into this scope's locale.
    #[must_use]
    pub fn npgettext<'a>(
        &'a self,
        context: &str,
        singular: &'a str,
        plural: &'a str,
        n: u64,
    ) -> &'a str {
        self.gettext
            .catalogs()
            .npgettext(self.locale(), context, singular, plural, n)
    }
}

/// The current locale's folder name, such as `de_DE`, or `None` outside a [`LocaleScope`].
#[must_use]
pub fn current_locale() -> Option<String> {
    LocaleScope::with_current(|scope| scope.locale().to_owned())
}

/// The current locale's BCP 47 tag, such as `de-DE`, or `None` outside a [`LocaleScope`].
#[must_use]
pub fn current_locale_tag() -> Option<String> {
    LocaleScope::with_current(LocaleScope::tag)
}

/// Translates `msgid` into the current locale.
///
/// Outside a [`LocaleScope`], such as in a job that didn't choose a locale, it returns `msgid`.
#[must_use]
pub fn gettext(msgid: &str) -> String {
    LocaleScope::with_current(|scope| scope.gettext(msgid).to_owned())
        .unwrap_or_else(|| msgid.to_owned())
}

/// Translates a message with plural forms into the current locale, choosing the form for `n` by
/// the locale's `Plural-Forms`. Untranslated, it returns `singular` when `n == 1` and `plural`
/// otherwise.
#[must_use]
pub fn ngettext(singular: &str, plural: &str, n: u64) -> String {
    LocaleScope::with_current(|scope| scope.ngettext(singular, plural, n).to_owned())
        .unwrap_or_else(|| untranslated(singular, plural, n).to_owned())
}

/// Translates `msgid` in a `msgctxt` into the current locale.
#[must_use]
pub fn pgettext(context: &str, msgid: &str) -> String {
    LocaleScope::with_current(|scope| scope.pgettext(context, msgid).to_owned())
        .unwrap_or_else(|| msgid.to_owned())
}

/// Translates a message with plural forms in a `msgctxt` into the current locale.
#[must_use]
pub fn npgettext(context: &str, singular: &str, plural: &str, n: u64) -> String {
    LocaleScope::with_current(|scope| scope.npgettext(context, singular, plural, n).to_owned())
        .unwrap_or_else(|| untranslated(singular, plural, n).to_owned())
}

/// Fills placeholders when there are values for them. Without values the text is left alone, as
/// PHP code that calls `_()` without `sprintf` leaves `100%` and `%%` as written.
pub(crate) fn fill(text: &str, args: &[Arg]) -> String {
    if args.is_empty() {
        text.to_owned()
    } else {
        sprintf(text, args)
    }
}

/// Translates `msgid` into the current locale and fills its placeholders with [`sprintf`], as the
/// template function of the same name does. Without values (`()`), the text is returned as it is,
/// `%%` included.
///
/// ```
/// use laravel_rust_gettext::__;
///
/// // Outside a scope the msgid is used, with its placeholders filled in.
/// assert_eq!(__("Hello %1$s, you have %2$d messages", ("Ada", 3)), "Hello Ada, you have 3 messages");
/// assert_eq!(__("Done: 100%", ()), "Done: 100%");
/// ```
#[must_use]
pub fn __(msgid: &str, args: impl Args) -> String {
    let args = args.into_args();
    LocaleScope::with_current(|scope| fill(scope.gettext(msgid), &args))
        .unwrap_or_else(|| fill(msgid, &args))
}

/// [`ngettext`] with placeholders filled, as [`__`] does. `n` only chooses the form; pass it in
/// `args` too when the text shows it: `_n("%d file", "%d files", n, [n])`.
#[must_use]
pub fn _n(singular: &str, plural: &str, n: u64, args: impl Args) -> String {
    let args = args.into_args();
    LocaleScope::with_current(|scope| fill(scope.ngettext(singular, plural, n), &args))
        .unwrap_or_else(|| fill(untranslated(singular, plural, n), &args))
}

/// [`pgettext`] with placeholders filled, as [`__`] does.
#[must_use]
pub fn _p(context: &str, msgid: &str, args: impl Args) -> String {
    let args = args.into_args();
    LocaleScope::with_current(|scope| fill(scope.pgettext(context, msgid), &args))
        .unwrap_or_else(|| fill(msgid, &args))
}

/// [`npgettext`] with placeholders filled, as [`__`] does.
#[must_use]
pub fn _np(context: &str, singular: &str, plural: &str, n: u64, args: impl Args) -> String {
    let args = args.into_args();
    LocaleScope::with_current(|scope| fill(scope.npgettext(context, singular, plural, n), &args))
        .unwrap_or_else(|| fill(untranslated(singular, plural, n), &args))
}
