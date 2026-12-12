//! Destinations for batches of telemetry events.

use super::calculate_json_checksum;
use crate::TelemetrySinkSettings;
use anyhow::Result;
use futures::future::BoxFuture;
use http_client::{HttpClient as _, HttpClientWithUrl, Method, Request};
use std::sync::Arc;
use telemetry_events::EventRequestBody;
use url::Url;

/// Receives batches of events that were flushed from the queue.
pub trait TelemetrySink: Send + Sync {
    fn send(&self, body: EventRequestBody) -> BoxFuture<'static, Result<()>>;
}

/// POSTs batches as JSON in Zed's telemetry protocol: to `endpoint` if one is
/// configured, otherwise to Zed's telemetry API.
pub struct ZedHttpSink {
    http_client: Arc<HttpClientWithUrl>,
    endpoint: Option<Url>,
}

impl ZedHttpSink {
    pub fn new(http_client: Arc<HttpClientWithUrl>, endpoint: Option<Url>) -> Self {
        Self {
            http_client,
            endpoint,
        }
    }

    fn build_request(&self, body: &EventRequestBody) -> Result<Request<http_client::AsyncBody>> {
        let json_bytes = serde_json::to_vec(body)?;
        let checksum = calculate_json_checksum(&json_bytes).unwrap_or_default();
        let url = match &self.endpoint {
            Some(endpoint) => endpoint.clone(),
            None => self
                .http_client
                .build_zed_api_url("/telemetry/events", &[])?,
        };
        Ok(Request::builder()
            .method(Method::POST)
            .uri(url.as_ref())
            .header("Content-Type", "application/json")
            .header("x-zed-checksum", checksum)
            .body(json_bytes.into())?)
    }
}

impl TelemetrySink for ZedHttpSink {
    fn send(&self, body: EventRequestBody) -> BoxFuture<'static, Result<()>> {
        let request = self.build_request(&body);
        let http_client = self.http_client.clone();
        Box::pin(async move {
            let response = http_client.send(request?).await?;
            if response.status() != 200 {
                log::error!("Failed to send events: HTTP {:?}", response.status());
            }
            Ok(())
        })
    }
}

/// Whether events may be sent to `url`: `https`, or `http` on a loopback address.
pub fn is_allowed_endpoint(url: &Url) -> bool {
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

/// The sink the settings select, or `None` if events are to be dropped. An unusable
/// endpoint also yields `None`: events are never redirected to Zed's API instead.
pub fn sink_for_settings(
    settings: &TelemetrySinkSettings,
    http_client: &Arc<HttpClientWithUrl>,
) -> Option<Arc<dyn TelemetrySink>> {
    match settings.sink {
        settings::TelemetrySink::None => None,
        settings::TelemetrySink::Zed => {
            let endpoint = match settings.endpoint.as_deref() {
                None => None,
                Some(endpoint) => match Url::parse(endpoint) {
                    Ok(url) if is_allowed_endpoint(&url) => Some(url),
                    _ => {
                        log::error!(
                            "telemetry endpoint must be https, or http on a loopback address; not sending events"
                        );
                        return None;
                    }
                },
            };
            Some(Arc::new(ZedHttpSink::new(http_client.clone(), endpoint)))
        }
    }
}
