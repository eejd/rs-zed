use collections::HashMap;
use extension::{
    DownloadFileCapability, ExtensionCapability, NpmInstallPackageCapability, ProcessExecCapability,
};
use settings::{ExtensionRegistryContent, ExtensionRegistryKind, RegisterSetting, Settings};
use std::sync::Arc;
use url::Url;

#[derive(Debug, Default, Clone, RegisterSetting)]
pub struct ExtensionSettings {
    /// The extensions that should be automatically installed by Zed.
    ///
    /// This is used to make functionality provided by extensions (e.g., language support)
    /// available out-of-the-box.
    ///
    /// Default: { "html": true }
    pub auto_install_extensions: HashMap<Arc<str>, bool>,
    pub auto_update_extensions: HashMap<Arc<str>, bool>,
    pub suggest_extensions: bool,
    pub check_extensions_on_startup: bool,
    /// Validated, enabled registries ordered by priority (lowest number first).
    pub registries: Vec<ExtensionRegistryConfig>,
    pub granted_capabilities: Vec<ExtensionCapability>,
}

/// A validated extension registry from settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionRegistryConfig {
    pub id: Arc<str>,
    pub kind: ExtensionRegistryKind,
    pub url: Url,
    pub priority: i32,
}

/// Whether `url` may be used for a registry or an archive download: `https`,
/// or `http` on a loopback address.
pub fn is_allowed_registry_url(url: &Url) -> bool {
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => match url.host() {
            Some(url::Host::Domain(domain)) => domain == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

fn registries_from_content(content: &[ExtensionRegistryContent]) -> Vec<ExtensionRegistryConfig> {
    let mut registries: Vec<ExtensionRegistryConfig> = Vec::new();
    for registry in content {
        if !registry.enabled.unwrap_or(true) {
            continue;
        }
        let url = match Url::parse(&registry.url) {
            Ok(url) if is_allowed_registry_url(&url) => url,
            _ => {
                log::error!(
                    "ignoring extension registry {:?}: url must be https, or http on a loopback address",
                    registry.id
                );
                continue;
            }
        };
        if registries.iter().any(|existing| existing.id == registry.id) {
            log::error!("ignoring duplicate extension registry {:?}", registry.id);
            continue;
        }
        registries.push(ExtensionRegistryConfig {
            id: registry.id.clone(),
            kind: registry.kind,
            url,
            priority: registry.priority.unwrap_or(100),
        });
    }
    // Stable: ties keep their order in the settings list.
    registries.sort_by_key(|registry| registry.priority);
    registries
}

impl ExtensionSettings {
    /// Returns whether the given extension should be auto-installed.
    pub fn should_auto_install(&self, extension_id: &str) -> bool {
        self.auto_install_extensions
            .get(extension_id)
            .copied()
            .unwrap_or(true)
    }

    pub fn should_auto_update(&self, extension_id: &str) -> bool {
        self.auto_update_extensions
            .get(extension_id)
            .copied()
            .unwrap_or(true)
    }
}

impl Settings for ExtensionSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        Self {
            auto_install_extensions: content.extension.auto_install_extensions.clone(),
            auto_update_extensions: content.extension.auto_update_extensions.clone(),
            suggest_extensions: content.extension.suggest_extensions.unwrap_or(true),
            check_extensions_on_startup: content
                .extension
                .check_extensions_on_startup
                .unwrap_or(true),
            registries: registries_from_content(
                content
                    .extension
                    .extension_registries
                    .as_deref()
                    .unwrap_or_default(),
            ),
            granted_capabilities: content
                .extension
                .granted_extension_capabilities
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|capability| match capability {
                    settings::ExtensionCapabilityContent::ProcessExec { command, args } => {
                        ExtensionCapability::ProcessExec(ProcessExecCapability { command, args })
                    }
                    settings::ExtensionCapabilityContent::DownloadFile { host, path } => {
                        ExtensionCapability::DownloadFile(DownloadFileCapability { host, path })
                    }
                    settings::ExtensionCapabilityContent::NpmInstallPackage { package } => {
                        ExtensionCapability::NpmInstallPackage(NpmInstallPackageCapability {
                            package,
                        })
                    }
                })
                .collect(),
        }
    }
}
