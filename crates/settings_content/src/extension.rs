use std::sync::Arc;

use collections::HashMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use settings_macros::{MergeFrom, with_fallible_options};

#[with_fallible_options]
#[derive(Debug, PartialEq, Clone, Serialize, Deserialize, JsonSchema, MergeFrom)]
pub struct ExtensionSettingsContent {
    /// The extensions that should be automatically installed by Zed.
    ///
    /// This is used to make functionality provided by extensions (e.g., language support)
    /// available out-of-the-box.
    ///
    /// Default: { "html": true }
    #[serde(default)]
    pub auto_install_extensions: HashMap<Arc<str>, bool>,
    #[serde(default)]
    pub auto_update_extensions: HashMap<Arc<str>, bool>,
    /// Whether to suggest installing extensions based on the files you open.
    ///
    /// Default: true
    pub suggest_extensions: Option<bool>,
    /// Whether to contact the extension registry on startup to install
    /// `auto_install_extensions` and to check installed extensions for updates.
    ///
    /// When false, the registry is only contacted on request: when the
    /// extensions page is opened, an extension is installed, or the
    /// `zed: check extension updates` action is run.
    ///
    /// Default: true
    pub check_extensions_on_startup: Option<bool>,
    /// The registries extensions are searched in, installed from and updated from.
    ///
    /// Only honored in user settings. When empty, the registry configured by
    /// `server_url` (Zed's extension API) is used. A registry is a source of
    /// executable code: add only registries you trust.
    ///
    /// Default: []
    pub extension_registries: Option<Vec<ExtensionRegistryContent>>,
    /// The capabilities granted to extensions.
    pub granted_extension_capabilities: Option<Vec<ExtensionCapabilityContent>>,
}

impl Default for ExtensionSettingsContent {
    fn default() -> Self {
        Self {
            auto_install_extensions: HashMap::default(),
            auto_update_extensions: HashMap::default(),
            suggest_extensions: None,
            check_extensions_on_startup: None,
            extension_registries: None,
            granted_extension_capabilities: None,
        }
    }
}

/// A capability for an extension.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExtensionCapabilityContent {
    #[serde(rename = "process:exec")]
    ProcessExec {
        /// The command to execute.
        command: String,
        /// The arguments to pass to the command. Use `*` for a single wildcard argument.
        /// If the last element is `**`, then any trailing arguments are allowed.
        args: Vec<String>,
    },
    DownloadFile {
        host: String,
        path: Vec<String>,
    },
    #[serde(rename = "npm:install")]
    NpmInstallPackage {
        package: String,
    },
}

/// A configured extension registry.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize, JsonSchema, MergeFrom)]
pub struct ExtensionRegistryContent {
    /// Identifies the registry; recorded as the origin of extensions installed from it.
    pub id: Arc<str>,
    /// The protocol the registry speaks.
    pub kind: ExtensionRegistryKind,
    /// For `zed_api`, the base URL (used verbatim, e.g. `https://ext.example.org`).
    /// For `static_index`, the URL of the `index.json`. Must be `https`, or `http`
    /// on a loopback address.
    pub url: String,
    /// Whether the registry is used.
    ///
    /// Default: true
    pub enabled: Option<bool>,
    /// Lower numbers win when several registries offer the same extension.
    /// Ties are broken by position in the list.
    ///
    /// Default: 100
    pub priority: Option<i32>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, JsonSchema, MergeFrom)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionRegistryKind {
    /// Zed's extension API (`/extensions`, `/extensions/updates`, ...).
    ZedApi,
    /// A single JSON index listing extension versions and archive URLs with SHA-256 sums.
    StaticIndex,
}
