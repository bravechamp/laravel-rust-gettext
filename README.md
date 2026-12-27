# laravel-rust-gettext

Gettext `.mo` catalogs for [Laravel for Rust](https://crates.io/crates/laravel-rust)
applications whose translations are keyed by their English source text (`msgid`), for example an
app migrating PHP gettext catalogs.

- Loads `<root>/<locale>/LC_MESSAGES/*.mo`, laying later files over earlier ones.
- Chooses plural forms with each catalog's own `Plural-Forms` header.
- Fills PHP/C `sprintf` placeholders: `%s`, `%d`, `%1$s`, `%2$d`, `%%`.
- Picks each request's locale from your own resolver, then `Accept-Language`, then a default.
- Adds `__`, `_n`, `_p`, `_np` and `locale` to MiniJinja views.

The `.mo` parser and the plural expression evaluator are written in this crate; it depends only on
`laravel-rust` and `tokio`, which the framework already uses.

## Install

```shell
cargo add laravel-rust-gettext
```

Register the provider and add the middleware in `src/app.rs`. The middleware belongs in the `web`
group, which starts the session first, so a resolver can read the logged-in user:

```rust
use laravel::Application;
use laravel_rust_gettext::{GettextServiceProvider, SetLocale};

Application::configure()
    .with_providers(|providers| {
        providers.add(GettextServiceProvider);
    })
    .with_middleware(|middleware, _| {
        middleware.web(|web| {
            web.append(SetLocale::new().resolve_with(|request| {
                Box::pin(async move {
                    // The user's saved choice, such as "de_DE" or "de-DE"; `None` to use the header.
                    let user: Option<User> = request.user().await.ok().flatten();
                    user.and_then(|user| user.locale)
                })
            }));
        });
    })
```

`SetLocale::new()` without `resolve_with` uses the header and the default only.

## Configuration

| Field of `GettextConfig` | Variable | Default |
| --- | --- | --- |
| `path` | `GETTEXT_PATH` | `locale`, relative to the application's base path |
| `default_locale` | `GETTEXT_LOCALE` | `en_US` |

Override them in code with `config.section_mut::<GettextConfig>()` inside `with_config`.

The application refuses to start when the directory is missing or a catalog can't be read, and
the error names the file:

```text
the gettext catalogs can't be loaded: /srv/app/locale/de_DE/LC_MESSAGES/messages.mo: is not a valid .mo file: it does not start with the .mo magic number
```

## Catalogs

```text
locale/
├── de_DE/LC_MESSAGES/messages.mo
├── de_DE/LC_MESSAGES/zz-site-custom.mo
├── fr_FR/LC_MESSAGES/messages.mo
└── en_US/LC_MESSAGES/            (empty: English is the msgid language)
```

Each folder with an `LC_MESSAGES` folder is a locale, named after the folder. All `*.mo` files in
it are read in file-name order, and a later file replaces the messages it has while the others
stay. To reword a few strings for one install, drop `zz-site-custom.mo` next to `messages.mo`.

- An empty translation (`msgstr ""`) counts as missing, and a later file's empty translation does
  not erase an earlier one.
- The first file of a locale that declares `Plural-Forms` decides its plural rule; later files
  can't change it. A catalog without the header uses `n != 1`.
- Only UTF-8 (or ASCII) catalogs are supported. Others fail at startup; convert them with
  `msgconv --to-code=UTF-8`.
- Both byte orders of `.mo` are read. Contexts (`msgctxt`) and plural forms are supported.

## Translating in Rust

Inside a request that went through `SetLocale`, these use the request's locale. Without a
translation, they return the `msgid`, or for plurals `singular` when `n == 1` and `plural`
otherwise, as gettext does.

```rust
use laravel_rust_gettext::{__, _n, _np, _p, current_locale, current_locale_tag, gettext, ngettext, npgettext, pgettext};

gettext("Settings");                                   // "Einstellungen"
ngettext("%d file", "%d files", 3);                    // "%d Dateien"
pgettext("verb", "Open");                              // "Öffnen"
npgettext("inbox", "%d message", "%d messages", 1);    // "%d Nachricht"

// The same, with placeholders filled:
__("Hello %s", ["Ada"]);                               // "Hallo Ada"
__("Welcome back, %1$s! You have %2$d new messages.", ("Ada", 4));
_n("%d file", "%d files", n, [n]);                     // `n` chooses the form; pass it to show it
_p("verb", "Open", ());
_np("inbox", "%d message", "%d messages", n, [n]);

current_locale();       // Some("de_DE"), the catalog folder name
current_locale_tag();   // Some("de-DE"), its BCP 47 tag
```

Placeholder values are `()`, an array or `Vec` of one type, a slice, or a tuple of up to eight
values of different types (strings, integers and floats).

For a locale you name, use the `Gettext` service, which the provider registers:

```rust
use laravel::container::Inject;
use laravel_rust_gettext::Gettext;

async fn export(gettext: Inject<Gettext>) -> String {
    gettext.catalogs().gettext("fr_FR", "Settings").to_owned()
}
```

### Outside a request

Queued jobs, console commands and scheduled tasks have no request locale; the free functions
there return the `msgid`. Run the work in a locale instead:

```rust
let gettext = laravel::resolve::<Gettext>().await?;

gettext.with_locale(&recipient.locale, async {
    send_reminder(&recipient).await
}).await;

let subject = gettext.with_locale_sync("de_DE", || __("Your invoice %s", [number]));
```

The locale is matched as for a request (`de`, `de-DE` and `de_DE` all find `de_DE`), and one that
isn't on offer runs in the default locale.

The locale follows the task. A task spawned with `tokio::spawn` or `laravel::task::spawn` doesn't
inherit it: capture `LocaleScope::current()` before spawning and run the task's future with
`scope.run(future)`.

## Templates

```html
<html lang="{{ locale() }}">
  <h1>{{ __("Hello %s", user.name) }}</h1>
  <p>{{ _n("%d file", "%d files", files|length, files|length) }}</p>
  <button>{{ _p("verb", "Open") }}</button>
  <p>{{ _np("inbox", "%d message", "%d messages", count, count) }}</p>
</html>
```

`locale()` returns the BCP 47 tag (`de-DE`, `sr-Latn-RS`), so it can go straight into an HTML
`lang` attribute or a formatting filter that takes ICU locale IDs. A view rendered outside a request
that went through `SetLocale` uses the default locale.

The output is escaped like any other value, translation included. A translation that contains
markup needs `|safe`, and then its placeholder values are not escaped either.

Laravel for Rust has a `__` view function of its own, for its JSON translations in `lang`.
This crate's `__` replaces it and does its job too, so Laravel's own templates, such as the
password reset email, keep working:

- A `msgid` that the catalogs don't translate is looked up in the `lang` files, in Laravel's
  current language (see [Choosing the locale](#choosing-the-locale)).
- Keyword arguments fill `:name` placeholders as Laravel does, `:Name` and `:NAME` included:
  `{{ __("This link expires in :minutes minutes.", minutes=60) }}`. Positional arguments still
  fill `%s` placeholders. A `none` value fills either kind with nothing, as Laravel does.

Laravel's `trans_choice` stays as it is. If another package registers `_n`, `_p`, `_np` or
`locale`, the provider registered later wins.

## Choosing the locale

`SetLocale` takes the first of:

1. the resolver's answer, when it matches a locale on offer (otherwise it is ignored);
2. the `Accept-Language` header;
3. the default locale.

The locales on offer are the loaded folders plus the default, which is offered without a catalog
because untranslated text is in its language.

`Accept-Language` ranges are tried by `q`, highest first (`q=0` and `*` are ignored). For each
range, the same language and region wins (`de-DE` → `de_DE`). Otherwise a locale of the same
language does, preferring one that a later range names exactly, then one in the script asked for,
then one without a region (`de`), then the default, then the first in sorted order. So `de-AT`
finds `de_DE`, and `de-CH, de-DE;q=0.9` with `de_AT` and `de_DE` on offer finds `de_DE`.

When the header could decide, the response gets `Vary: Accept-Language`.

`SetLocale` also sets Laravel's own language to the chosen locale (`laravel::lang::set_locale`),
so the messages Laravel translates from `lang/*.json` follow it: `de_DE` reads `lang/de_DE.json`,
then `lang/de.json`.

## Behaviour notes and limits

- Placeholders are filled only when values are given: `__("100%", ())` stays `100%`, as PHP code
  that calls `_()` without `sprintf` leaves it. With values, an unknown conversion or a missing
  value stays in the text as written (`%3$s`), and nothing panics. Supported conversions are `s`,
  `d`, `i`, `u`, `f`, `F`, `x`, `X`, `o`, `b` and `c`, with PHP's flags, width and precision.
- Plural expressions are parsed once at startup. Division or modulo by zero, or a form past
  `nplurals`, selects the last form; a missing or empty form falls back to the `msgid` rule.
  Plural counts are unsigned; templates count a negative number by its size and a fraction by its
  whole part.
- Catalogs are loaded once. Changes need a restart; there is no hot reload.
- `.po` files are not read; compile them with `msgfmt`.
- Laravel's own messages, validation errors included, come from its `lang/*.json` files, not from
  the catalogs. Run `laravel lang:publish de` to get them for translating.

## Compatibility

laravel-rust-gettext 0.1 works with laravel-rust 0.7. Minimum Rust version: 1.99.

## License

MIT
