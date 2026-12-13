use std::sync::Arc;

use client::{Client, UserStore};
use cloud_api_types::Plan;
use gpui::{Entity, IntoElement, ParentElement};
use language_model::{LanguageModelRegistry, ZED_CLOUD_PROVIDER_ID};
use ui::prelude::*;

use crate::{AgentPanelOnboardingCard, ApiKeysWithoutProviders, ZedAiOnboarding};

pub struct AgentPanelOnboarding {
    user_store: Entity<UserStore>,
    client: Arc<Client>,
    has_configured_providers: bool,
    continue_with_zed_ai: Arc<dyn Fn(&mut Window, &mut App)>,
}

impl AgentPanelOnboarding {
    pub fn new(
        user_store: Entity<UserStore>,
        client: Arc<Client>,
        continue_with_zed_ai: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(
            &LanguageModelRegistry::global(cx),
            |this: &mut Self, _registry, event: &language_model::Event, cx| match event {
                language_model::Event::ProviderStateChanged(_)
                | language_model::Event::AddedProvider(_)
                | language_model::Event::RemovedProvider(_)
                | language_model::Event::ProvidersChanged => {
                    this.has_configured_providers = Self::has_configured_providers(cx)
                }
                _ => {}
            },
        )
        .detach();

        Self {
            user_store,
            client,
            has_configured_providers: Self::has_configured_providers(cx),
            continue_with_zed_ai: Arc::new(continue_with_zed_ai),
        }
    }

    fn has_configured_providers(cx: &App) -> bool {
        LanguageModelRegistry::read_global(cx)
            .visible_providers()
            .iter()
            .any(|provider| provider.is_authenticated(cx) && provider.id() != ZED_CLOUD_PROVIDER_ID)
    }
}

impl AgentPanelOnboarding {
    /// Zed's cloud provider is absent from the registry when it is disabled, in which case
    /// there are no plans, trials or sign-in to talk about.
    fn cloud_provider_available(cx: &App) -> bool {
        LanguageModelRegistry::read_global(cx)
            .provider(&ZED_CLOUD_PROVIDER_ID)
            .is_some()
    }

    fn render_without_cloud_provider(&self) -> AgentPanelOnboardingCard {
        let dismiss = self.continue_with_zed_ai.clone();
        AgentPanelOnboardingCard::new()
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(Headline::new("Set up an AI provider"))
                    .child(
                        Label::new(
                            "Use a local model server such as Ollama, LM Studio or llama.cpp, or an API key from a provider of your choice.",
                        )
                        .color(Color::Muted)
                        .mb_2(),
                    )
                    .child(
                        Button::new("continue-without-cloud-provider", "Continue")
                            .full_width()
                            .style(ButtonStyle::Tinted(ui::TintColor::Accent))
                            .on_click(move |_, window, cx| dismiss(window, cx)),
                    ),
            )
            .when(!self.has_configured_providers, |this| {
                this.child(ApiKeysWithoutProviders::new())
            })
    }
}

impl Render for AgentPanelOnboarding {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !Self::cloud_provider_available(cx) {
            return self.render_without_cloud_provider();
        }

        let enrolled_in_trial = self
            .user_store
            .read(cx)
            .plan()
            .is_some_and(|plan| plan == Plan::ZedProTrial);

        let is_pro_user = self
            .user_store
            .read(cx)
            .plan()
            .is_some_and(|plan| plan == Plan::ZedPro);

        let onboarding = ZedAiOnboarding::new(
            self.client.clone(),
            &self.user_store,
            self.continue_with_zed_ai.clone(),
            cx,
        )
        .with_dismiss({
            let callback = self.continue_with_zed_ai.clone();
            move |window, cx| callback(window, cx)
        });

        AgentPanelOnboardingCard::new()
            .child(onboarding)
            .map(|this| {
                if enrolled_in_trial || is_pro_user || self.has_configured_providers {
                    this
                } else {
                    this.child(ApiKeysWithoutProviders::new())
                }
            })
    }
}
