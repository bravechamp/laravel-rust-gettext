# Changelog

All notable changes to this project are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

### Added

- `.mo` parsing in both byte orders, with `msgctxt`, plural forms and UTF-8 checks.
- `Catalogs::load` for `<root>/<locale>/LC_MESSAGES/*.mo`, laying later files over earlier ones.
- `Plural-Forms` expressions, parsed once and evaluated without panicking.
- `gettext`, `ngettext`, `pgettext`, `npgettext` for the current locale, and the same lookups on
  `Catalogs` for a named locale.
- `sprintf` with PHP placeholders, and `__`, `_n`, `_p`, `_np` that translate and fill them.
- The `SetLocale` middleware: an app resolver, then `Accept-Language`, then the default. It also
  sets Laravel's own language (`laravel::lang::set_locale`) to the chosen locale.
- `Gettext::with_locale` and `LocaleScope` for work outside a request.
- `GettextServiceProvider` with `GETTEXT_PATH` and `GETTEXT_LOCALE`, and the MiniJinja functions
  `__`, `_n`, `_p`, `_np` and `locale`. `__` also takes Laravel's keyword arguments and falls back
  to the application's `lang` translations, since it replaces Laravel's function of that name.
- Support for laravel-rust 0.5.
