//! The service provider and its settings.

use std::path::PathBuf;

use laravel::config::{Config, Env, Section};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::catalog::Catalogs;
use crate::scope::Gettext;

/// The settings of the gettext package.
///
/// | Field | Variable | Default |
/// | --- | --- | --- |
/// | `path` | `GETTEXT_PATH` | `locale`, relative to the application's base path |
/// | `default_locale` | `GETTEXT_LOCALE` | `en_US` |
///
/// Change them in code with `config.section_mut::<GettextConfig>()` in `with_config`.
#[derive(Clone, Debug, Section)]
pub struct GettextConfig {
    /// The catalog directory, laid out as `<path>/<locale>/LC_MESSAGES/*.mo`. A relative path is
    /// resolved against the application's base path.
    #[env("GETTEXT_PATH", default = "locale")]
    pub path: PathBuf,
    /// The locale used when nothing else chooses one, by folder name, such as `en_US` or
    /// `de_DE`. It is offered even without a catalog, for the language the `msgid`s are in.
    #[env("GETTEXT_LOCALE", default = "en_US")]
    pub default_locale: String,
}

/// Why the catalogs could not be loaded, kept from `register` until `boot` can report it.
struct LoadFailure(Option<String>);

/// Loads the catalogs and registers [`Gettext`] as a service.
///
/// It reads [`GettextConfig`], loads every catalog under its `path` once, while the application
/// starts, and registers the [`Gettext`] service (take it as `Inject<Gettext>`). With the
/// `minijinja` feature it also adds the `__`, `_n`, `_p`, `_np` and `locale` functions to views.
///
/// The application then refuses to start when the directory is missing or a catalog is
/// malformed, with an error naming the file.
///
/// It does not choose a request's locale: add the [`SetLocale`](crate::SetLocale) middleware
/// for that.
#[derive(Clone, Copy, Debug, Default)]
pub struct GettextServiceProvider;

impl ServiceProvider for GettextServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<GettextConfig>().clone();
        let path = if config.path.is_relative() {
            app.config().app.base_path.join(&config.path)
        } else {
            config.path.clone()
        };

        let (catalogs, failure) = match Catalogs::load(&path) {
            Ok(catalogs) => (catalogs, None),
            Err(error) => (Catalogs::new(), Some(error.to_string())),
        };
        let gettext = Gettext::new(catalogs, config.default_locale);

        #[cfg(feature = "minijinja")]
        {
            let gettext = gettext.clone();
            app.views()
                .minijinja(move |environment| crate::view::register(environment, &gettext));
        }

        app.instance(gettext);
        app.instance(LoadFailure(failure));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        match &app.resolve::<LoadFailure>().await?.0 {
            Some(failure) => Err(laravel::Error::msg(format!(
                "the gettext catalogs can't be loaded: {failure}"
            ))),
            None => Ok(()),
        }
    }
}
