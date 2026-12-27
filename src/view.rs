//! Translation functions for `MiniJinja` views.

use std::borrow::Cow;

use laravel::context::Context;
use laravel::view::minijinja::value::{Kwargs, Rest, Value, ValueKind};
use laravel::view::minijinja::{Environment, Error, ErrorKind};

use crate::format::Arg;
use crate::scope::{Gettext, LocaleScope, fill};

/// Adds `__`, `_n`, `_p`, `_np` and `locale`. Outside a [`LocaleScope`] they use `gettext`'s
/// default locale.
///
/// Laravel registers a `__` of its own for its JSON translations, and this one replaces it, so it
/// does that job too: a `msgid` the catalogs don't translate is looked up in the application's
/// `lang` files, and keyword arguments fill `:name` placeholders. Laravel's own templates, such
/// as the password reset email, call it that way.
pub(crate) fn register(environment: &mut Environment<'static>, gettext: &Gettext) {
    let scope = {
        let gettext = gettext.clone();
        move || LocaleScope::current().unwrap_or_else(|| gettext.default_scope())
    };

    let current = scope.clone();
    environment.add_function(
        "__",
        move |msgid: &str, args: Rest<Value>, names: Kwargs| -> Result<String, Error> {
            let scope = current();
            let text = match scope.translation(msgid) {
                Some(translated) => fill(translated, &values(&args)),
                None => fill(&lang_translation(msgid), &values(&args)),
            };
            replace_names(&text, &names)
        },
    );

    let current = scope.clone();
    environment.add_function(
        "_n",
        move |singular: &str, plural: &str, n: Value, args: Rest<Value>| -> Result<String, Error> {
            let n = count(&n, "_n")?;
            Ok(fill(
                current().ngettext(singular, plural, n),
                &values(&args),
            ))
        },
    );

    let current = scope.clone();
    environment.add_function(
        "_p",
        move |context: &str, msgid: &str, args: Rest<Value>| {
            fill(current().pgettext(context, msgid), &values(&args))
        },
    );

    let current = scope.clone();
    environment.add_function(
        "_np",
        move |context: &str,
              singular: &str,
              plural: &str,
              n: Value,
              args: Rest<Value>|
              -> Result<String, Error> {
            let n = count(&n, "_np")?;
            Ok(fill(
                current().npgettext(context, singular, plural, n),
                &values(&args),
            ))
        },
    );

    environment.add_function("locale", move || scope().tag());
}

/// The application's `lang` translation of `text`, in Laravel's current language. Outside the
/// application there are no `lang` files, and `text` is returned as it is.
fn lang_translation(text: &str) -> String {
    if Context::current().is_some() {
        laravel::lang::get!(text)
    } else {
        text.to_owned()
    }
}

/// Fills `:name` placeholders from keyword arguments, as Laravel's `__` does: `:Name`
/// capitalizes the value's first letter, `:NAME` all of it, and a placeholder without a value
/// stays as written.
fn replace_names(text: &str, names: &Kwargs) -> Result<String, Error> {
    let names = names
        .args()
        .map(|name| Ok((name, text_of(&names.get::<Value>(name)?))))
        .collect::<Result<Vec<_>, Error>>()?;
    if names.is_empty() {
        return Ok(text.to_owned());
    }

    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        output.push_str(&rest[..start]);
        rest = &rest[start + 1..];

        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        let (placeholder, after) = rest.split_at(end);
        if let Some(value) = replacement(placeholder, &names) {
            output.push_str(&value);
        } else {
            output.push(':');
            output.push_str(placeholder);
        }
        rest = after;
    }
    output.push_str(rest);
    Ok(output)
}

fn replacement<'a>(placeholder: &str, names: &'a [(&str, String)]) -> Option<Cow<'a, str>> {
    if let Some((_, value)) = names.iter().find(|(name, _)| *name == placeholder) {
        return Some(Cow::Borrowed(value));
    }
    names.iter().find_map(|(name, value)| {
        if placeholder == upper_first(name) {
            Some(Cow::Owned(upper_first(value)))
        } else if placeholder == name.to_uppercase() {
            Some(Cow::Owned(value.to_uppercase()))
        } else {
            None
        }
    })
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Template values as placeholder values: numbers stay numbers, everything else is its text.
fn values(args: &[Value]) -> Vec<Arg> {
    args.iter()
        .map(|value| {
            if let Some(text) = value.as_str() {
                return Arg::Str(text.to_owned());
            }
            if value.kind() == ValueKind::Number {
                if let Ok(whole) = i64::try_from(value.clone()) {
                    return Arg::from(whole);
                }
                if let Ok(whole) = u64::try_from(value.clone()) {
                    return Arg::from(whole);
                }
                if let Ok(float) = f64::try_from(value.clone()) {
                    return Arg::Float(float);
                }
            }
            Arg::Str(text_of(value))
        })
        .collect()
}

/// A template value as placeholder text. `None` is empty, as in Laravel's `__` and PHP's
/// `sprintf`, instead of the word `none`.
fn text_of(value: &Value) -> String {
    if value.is_none() {
        String::new()
    } else {
        value.to_string()
    }
}

/// The count that chooses a plural form. A negative count chooses by its size, and a fractional
/// one by its whole part, since gettext's rules are for whole, unsigned numbers.
fn count(value: &Value, function: &str) -> Result<u64, Error> {
    if let Ok(whole) = u64::try_from(value.clone()) {
        return Ok(whole);
    }
    if let Ok(whole) = i64::try_from(value.clone()) {
        return Ok(whole.unsigned_abs());
    }
    if value.kind() == ValueKind::Number
        && let Ok(float) = f64::try_from(value.clone())
        && float.is_finite()
    {
        // Saturates at `u64::MAX`, which is fine for choosing a form.
        return Ok(float.abs().trunc() as u64);
    }
    Err(Error::new(
        ErrorKind::InvalidOperation,
        format!("{function} needs a number to choose the plural form by, not `{value}`"),
    ))
}

#[cfg(test)]
mod tests {
    use laravel::view::minijinja::AutoEscape;

    use super::*;
    use crate::Catalogs;

    fn environment(default_locale: &str) -> (Environment<'static>, Gettext) {
        let catalogs = Catalogs::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/locale"
        ))
        .unwrap();
        let gettext = Gettext::new(catalogs, default_locale);
        let mut environment = Environment::new();
        environment.set_auto_escape_callback(|_| AutoEscape::Html);
        register(&mut environment, &gettext);
        (environment, gettext)
    }

    #[test]
    fn functions_translate_and_fill_placeholders() {
        let (environment, gettext) = environment("en_US");
        let template = r#"{{ __("Hello %s", name) }}|{{ _n("%d file", "%d files", n, n) }}|{{ _p("verb", "Open") }}|{{ _np("inbox", "%d message", "%d messages", 1, 1) }}|{{ locale() }}"#;

        let rendered = gettext.with_locale_sync("de_DE", || {
            environment.render_str(
                template,
                laravel::view::minijinja::context! { name => "<b>Ada</b>", n => 2 },
            )
        });

        assert_eq!(
            rendered.unwrap(),
            "Hallo &lt;b&gt;Ada&lt;&#x2f;b&gt;|2 Dateien|Öffnen|1 Nachricht im Posteingang|de-DE"
        );
    }

    #[test]
    fn outside_a_scope_the_default_locale_is_used() {
        let (environment, _) = environment("fr_FR");

        let rendered = environment.render_str(r#"{{ __("Settings") }} {{ locale() }}"#, ());

        assert_eq!(rendered.unwrap(), "Paramètres fr-FR");
    }

    #[test]
    fn keyword_arguments_fill_colon_placeholders() {
        let (environment, gettext) = environment("en_US");

        let rendered = environment.render_str(
            r#"{{ __("Welcome back, :name! :Name :NAME :other", name="ada") }}"#,
            (),
        );
        let translated = gettext.with_locale_sync("de_DE", || {
            environment.render_str(r#"{{ __("Hello %s", "Ada", unused="x") }}"#, ())
        });

        assert_eq!(rendered.unwrap(), "Welcome back, ada! Ada ADA :other");
        assert_eq!(translated.unwrap(), "Hallo Ada");
    }

    #[test]
    fn none_fills_placeholders_with_nothing() {
        let (environment, _) = environment("en_US");

        let rendered = environment.render_str(
            r#"{{ __("[:notes] [%s]", notes, notes=notes) }}"#,
            laravel::view::minijinja::context! { notes => None::<&str> },
        );

        assert_eq!(rendered.unwrap(), "[] []");
    }

    #[test]
    fn counts_must_be_numbers() {
        let (environment, _) = environment("en_US");

        assert_eq!(
            environment.render_str(r#"{{ _n("%d file", "%d files", -1, -1) }} {{ _n("%d file", "%d files", 2.7, 2.7) }}"#, ()).unwrap(),
            "-1 file 2 files"
        );
        let error = environment
            .render_str(r#"{{ _n("a", "b", "many") }}"#, ())
            .unwrap_err();
        assert!(error.to_string().contains("_n needs a number"), "{error}");
    }
}
