//! Translation functions for `MiniJinja` views.

use laravel::view::minijinja::value::{Rest, Value, ValueKind};
use laravel::view::minijinja::{Environment, Error, ErrorKind};

use crate::format::Arg;
use crate::scope::{Gettext, LocaleScope, fill};

/// Adds `__`, `_n`, `_p`, `_np` and `locale`. Outside a [`LocaleScope`] they use `gettext`'s
/// default locale.
pub(crate) fn register(environment: &mut Environment<'static>, gettext: &Gettext) {
    let scope = {
        let gettext = gettext.clone();
        move || LocaleScope::current().unwrap_or_else(|| gettext.default_scope())
    };

    let current = scope.clone();
    environment.add_function("__", move |msgid: &str, args: Rest<Value>| {
        fill(current().gettext(msgid), &values(&args))
    });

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
            Arg::Str(value.to_string())
        })
        .collect()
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
