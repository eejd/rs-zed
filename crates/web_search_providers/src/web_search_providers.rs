mod cloud;
mod searxng;

use client::{Client, UserStore};
use gpui::{App, Context, Entity};
use language_model::LanguageModelRegistry;
use settings::SettingsStore;
use std::sync::Arc;
use url::Url;
use web_search::{WebSearchProviderId, WebSearchRegistry};

pub fn init(client: Arc<Client>, user_store: Entity<UserStore>, cx: &mut App) {
    let registry = WebSearchRegistry::global(cx);
    registry.update(cx, |registry, cx| {
        register_web_search_providers(registry, client.clone(), user_store, cx);
    });
    sync_searxng_provider(&registry, &client, cx);
    let registry = registry.downgrade();
    cx.observe_global::<SettingsStore>(move |cx| {
        if let Some(registry) = registry.upgrade() {
            sync_searxng_provider(&registry, &client, cx);
        }
    })
    .detach();
}

/// The SearXNG URL from the settings, if it is set and may be used.
fn configured_searxng_url(cx: &App) -> Option<Url> {
    let url = cx
        .try_global::<SettingsStore>()?
        .merged_settings()
        .agent
        .as_ref()?
        .web_search
        .as_ref()?
        .searxng_url
        .clone()?;
    match Url::parse(&url) {
        Ok(url) if searxng::is_allowed_url(&url) => Some(url),
        _ => {
            log::error!(
                "agent.web_search.searxng_url must be https, or http on a loopback address"
            );
            None
        }
    }
}

/// Registers (and prefers) a SearXNG provider while one is configured.
fn sync_searxng_provider(registry: &Entity<WebSearchRegistry>, client: &Arc<Client>, cx: &mut App) {
    let id = WebSearchProviderId(searxng::SEARXNG_WEB_SEARCH_PROVIDER_ID.into());
    let url = configured_searxng_url(cx);
    registry.update(cx, |registry, cx| match url {
        Some(url) => {
            registry.register_provider(
                searxng::SearxngWebSearchProvider::new(client.http_client(), url),
                cx,
            );
            registry.set_active_provider(&id);
        }
        None => registry.unregister_provider(id),
    });
}

fn register_web_search_providers(
    registry: &mut WebSearchRegistry,
    client: Arc<Client>,
    user_store: Entity<UserStore>,
    cx: &mut Context<WebSearchRegistry>,
) {
    register_zed_web_search_provider(
        registry,
        client.clone(),
        user_store.clone(),
        &LanguageModelRegistry::global(cx),
        cx,
    );

    cx.subscribe(
        &LanguageModelRegistry::global(cx),
        move |this, registry, event, cx| {
            if let language_model::Event::DefaultModelChanged = event {
                register_zed_web_search_provider(
                    this,
                    client.clone(),
                    user_store.clone(),
                    &registry,
                    cx,
                )
            }
        },
    )
    .detach();
}

fn register_zed_web_search_provider(
    registry: &mut WebSearchRegistry,
    client: Arc<Client>,
    user_store: Entity<UserStore>,
    language_model_registry: &Entity<LanguageModelRegistry>,
    cx: &mut Context<WebSearchRegistry>,
) {
    let using_zed_provider = language_model_registry
        .read(cx)
        .default_model()
        .is_some_and(|default| default.is_provided_by_zed());
    if using_zed_provider {
        registry.register_provider(
            cloud::CloudWebSearchProvider::new(client, user_store, cx),
            cx,
        )
    } else {
        registry.unregister_provider(WebSearchProviderId(
            cloud::ZED_WEB_SEARCH_PROVIDER_ID.into(),
        ));
    }
}
