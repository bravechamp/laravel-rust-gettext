//! The middleware that chooses each request's locale.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use laravel::http::{HeaderValue, Middleware, Next, Request, Response};

use crate::scope::{Gettext, LocaleScope};

/// The future a [`SetLocale::resolve_with`] resolver returns.
pub type LocaleFuture<'a> = Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>>;

type Resolver = dyn for<'a> Fn(&'a Request) -> LocaleFuture<'a> + Send + Sync;

/// Chooses each request's locale and runs the rest of the request in it, so handlers,
/// [`gettext`](crate::gettext) and the template functions use it.
///
/// The locale is the first of:
///
/// 1. what the [resolver](Self::resolve_with) returns, such as the logged-in user's saved choice,
///    when it matches a locale on offer;
/// 2. the `Accept-Language` header, negotiated with [`Gettext::negotiate`];
/// 3. the default locale.
///
/// Locales on offer are the loaded catalogs plus the default; see [`Gettext`]. When the header
/// could decide, the response gets `Vary: Accept-Language`, so a shared cache doesn't serve one
/// visitor's language to another.
///
/// It also sets Laravel's own language to the chosen locale with [`laravel::lang::set_locale`],
/// so the messages Laravel translates from the `lang` directory, such as validation errors and
/// the password reset email, are in the same language.
///
/// Add it after the [`GettextServiceProvider`](crate::GettextServiceProvider) is registered,
/// usually to the `web` group, where it runs after the session has started and so can see the
/// logged-in user:
///
/// ```no_run
/// # #[derive(Clone)] struct User { locale: Option<String> }
/// # impl laravel::auth::Authenticatable for User {
/// #     type Id = u64;
/// #     fn auth_id(&self) -> u64 { 1 }
/// #     fn auth_password(&self) -> Option<&laravel::hash::PasswordHash> { None }
/// #     fn remember_token(&self) -> Option<&str> { None }
/// # }
/// use laravel::Application;
/// use laravel_rust_gettext::{GettextServiceProvider, SetLocale};
///
/// # fn configure() -> laravel::foundation::ApplicationBuilder {
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(GettextServiceProvider);
///     })
///     .with_middleware(|middleware, _| {
///         middleware.web(|web| {
///             web.append(SetLocale::new().resolve_with(|request| {
///                 Box::pin(async move {
///                     let user: Option<User> = request.user().await.ok().flatten();
///                     user.and_then(|user| user.locale)
///                 })
///             }));
///         });
///     })
/// # }
/// ```
#[derive(Clone, Default)]
pub struct SetLocale {
    resolver: Option<Arc<Resolver>>,
}

impl SetLocale {
    /// The middleware without a resolver: the header, then the default.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks `resolver` first. It returns a tag or folder name (`de`, `de-DE`, `de_DE`) matched as
    /// [`Gettext::find_locale`] does, or `None` to leave the choice to the header. A locale that
    /// isn't on offer is ignored, as `None` is.
    #[must_use]
    pub fn resolve_with<F>(mut self, resolver: F) -> Self
    where
        F: for<'a> Fn(&'a Request) -> LocaleFuture<'a> + Send + Sync + 'static,
    {
        self.resolver = Some(Arc::new(resolver));
        self
    }

    /// The scope for a request, and whether `Accept-Language` could have decided it.
    async fn choose(&self, gettext: &Gettext, request: &Request) -> (LocaleScope, bool) {
        if let Some(resolver) = &self.resolver
            && let Some(wanted) = resolver(request).await
            && let Some(locale) = gettext.find_locale(&wanted)
        {
            return (gettext.scope(locale), false);
        }
        let negotiated = request
            .header("accept-language")
            .and_then(|header| gettext.negotiate(header));
        let scope =
            negotiated.map_or_else(|| gettext.default_scope(), |locale| gettext.scope(locale));
        (scope, true)
    }
}

impl fmt::Debug for SetLocale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetLocale")
            .field("resolver", &self.resolver.is_some())
            .finish()
    }
}

impl Middleware for SetLocale {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let gettext = laravel::resolve::<Gettext>().await?;
        let (scope, by_header) = self.choose(&gettext, &request).await;
        laravel::lang::set_locale(scope.locale());
        let mut response = scope.run(next.run(request)).await;

        if by_header {
            let varies = response.headers().get_all("vary").iter().any(|value| {
                value.to_str().is_ok_and(|vary| {
                    vary.split(',').any(|name| {
                        name.trim().eq_ignore_ascii_case("accept-language") || name.trim() == "*"
                    })
                })
            });
            if !varies {
                response
                    .headers_mut()
                    .append("vary", HeaderValue::from_static("Accept-Language"));
            }
        }
        Ok(response)
    }
}
