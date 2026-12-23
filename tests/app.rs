//! The provider, middleware and template functions in a running application.

use laravel::container::Registrar;
use laravel::foundation::{ApplicationBuilder, ServiceProvider};
use laravel::testing::prelude::*;
use laravel::view::{View, data, view};
use laravel_rust_gettext::{GettextServiceProvider, SetLocale, current_locale, gettext};

/// Stands in for a package that ships `lang` translations, as Laravel's own messages are.
struct FixtureTranslations;

impl ServiceProvider for FixtureTranslations {
    fn register(&self, app: &mut Registrar) {
        app.translations(laravel::embed!("tests/fixtures/lang"));
    }
}

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("GETTEXT_PATH", "tests/fixtures/locale")
        .with_providers(|providers| {
            providers.add(GettextServiceProvider);
            providers.add(FixtureTranslations);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                // Stands in for a saved preference, such as a column on the logged-in user.
                web.append(SetLocale::new().resolve_with(|request| {
                    Box::pin(async move { request.header("x-saved-locale").map(str::to_owned) })
                }));
            });
        })
        .with_views(|views, _| {
            views.namespace("fixtures", "tests/fixtures/views");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/greeting", greeting);
                route.get("/framework", framework);
                route.get("/handler", handler);
            });
        })
}

fn create() -> Application {
    configure().create()
}

async fn greeting() -> View {
    view("fixtures::greeting", data! { name => "Ada", count => 3 })
}

/// Calls `__` as Laravel's own templates do, next to a gettext call.
async fn framework() -> View {
    view("fixtures::framework", data! { name => "Ada" })
}

async fn handler() -> String {
    format!(
        "{} {}",
        gettext("Settings"),
        current_locale().unwrap_or_default()
    )
}

#[laravel::test(app = create)]
async fn a_view_uses_the_locale_from_accept_language(app: Application) {
    let response = app
        .get("/greeting")
        .header("accept-language", "de-AT, en;q=0.5")
        .await;

    response
        .assert_ok()
        .assert_see(r#"<p lang="de-DE">Hallo Ada | 3 Dateien</p>"#)
        .assert_header_contains("vary", "Accept-Language");
}

#[laravel::test(app = create)]
async fn laravel_style_calls_use_the_lang_files_in_the_same_locale(app: Application) {
    app.get("/framework")
        .header("accept-language", "de")
        .await
        .assert_ok()
        .assert_see(
            r#"<p lang="de-DE">Passwort zurücksetzen | Dieser Link läuft in 60 Minuten ab. | Hallo Ada</p>"#,
        );
}

#[laravel::test(app = create)]
async fn the_resolver_wins_over_the_header(app: Application) {
    let response = app
        .get("/greeting")
        .header("accept-language", "de")
        .header("x-saved-locale", "fr")
        .await;

    response
        .assert_ok()
        .assert_see(r#"<p lang="fr-FR">Bonjour Ada | 3 fichiers</p>"#);
    assert!(
        response
            .header("vary")
            .is_none_or(|vary| !vary.contains("Accept-Language")),
        "the header didn't decide"
    );
}

#[laravel::test(app = create)]
async fn a_resolved_locale_that_is_not_loaded_falls_through_to_the_header(app: Application) {
    app.get("/greeting")
        .header("accept-language", "cs")
        .header("x-saved-locale", "it_IT")
        .await
        .assert_ok()
        .assert_see(r#"<p lang="cs-CZ">Hello Ada | 3 soubory</p>"#);
}

#[laravel::test(app = create)]
async fn an_unknown_language_gets_the_default(app: Application) {
    app.get("/greeting")
        .header("accept-language", "ja")
        .await
        .assert_ok()
        .assert_see(r#"<p lang="en-US">Hello Ada | 3 files</p>"#);
}

#[laravel::test]
async fn the_default_locale_comes_from_the_config() {
    configure()
        .with_env("GETTEXT_LOCALE", "de_DE")
        .create()
        .get("/greeting")
        .await
        .assert_ok()
        .assert_see(r#"<p lang="de-DE">Hallo Ada | 3 Dateien</p>"#);
}

#[laravel::test(app = create)]
async fn handlers_see_the_locale(app: Application) {
    app.get("/handler")
        .header("accept-language", "fr-CA")
        .await
        .assert_ok()
        .assert_see("Paramètres fr_FR");
}

#[laravel::test]
async fn a_malformed_catalog_stops_the_application_from_booting() {
    let error = configure()
        .with_env("GETTEXT_PATH", "tests/fixtures/broken")
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();

    assert!(
        error.contains("broken/de_DE/LC_MESSAGES/messages.mo"),
        "{error}"
    );
    assert!(error.contains("is not a valid .mo file"), "{error}");
}

#[laravel::test]
async fn a_missing_directory_stops_the_application_from_booting() {
    let error = configure()
        .with_env("GETTEXT_PATH", "tests/fixtures/nowhere")
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();

    assert!(error.contains("tests/fixtures/nowhere"), "{error}");
}
