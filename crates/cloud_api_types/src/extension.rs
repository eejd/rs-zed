use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use strum::EnumString;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ExtensionApiManifest {
    pub name: String,
    pub version: Arc<str>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub repository: String,
    pub schema_version: Option<i32>,
    pub wasm_api_version: Option<String>,
    #[serde(default)]
    pub provides: BTreeSet<ExtensionProvides>,
}

#[derive(
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Clone,
    Copy,
    Serialize,
    Deserialize,
    EnumString,
    strum::Display,
    strum::EnumIter,
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab-case")]
pub enum ExtensionProvides {
    Languages,
    Themes,
    IconThemes,
    Grammars,
    LanguageServers,
    DebugAdapters,
    ContextServers,
    /// Deprecated
    AgentServers,
    /// Deprecated
    SlashCommands,
    /// Deprecated
    IndexedDocsProviders,
    Snippets,
}

impl ExtensionProvides {
    pub fn is_deprecated(&self) -> bool {
        matches!(
            self,
            ExtensionProvides::AgentServers
                | ExtensionProvides::SlashCommands
                | ExtensionProvides::IndexedDocsProviders
        )
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ExtensionMetadata {
    pub id: Arc<str>,
    #[serde(flatten)]
    pub manifest: ExtensionApiManifest,
    pub published_at: DateTime<Utc>,
    pub download_count: u64,
    /// The id of the configured registry this entry came from. Not part of the
    /// registry wire formats; set by the client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<Arc<str>>,
}

/// A static extension registry index: one JSON document listing every available
/// extension version together with where to download it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Default)]
pub struct StaticExtensionIndex {
    #[serde(default)]
    pub extensions: Vec<StaticExtensionIndexEntry>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct StaticExtensionIndexEntry {
    #[serde(flatten)]
    pub metadata: ExtensionMetadata,
    /// Location of the extension's `archive.tar.gz`, absolute or relative to the index URL.
    pub download_url: String,
    /// Lowercase hex SHA-256 of the archive.
    pub sha256: String,
}

#[derive(Serialize, Deserialize)]
pub struct GetExtensionsResponse {
    pub data: Vec<ExtensionMetadata>,
}
