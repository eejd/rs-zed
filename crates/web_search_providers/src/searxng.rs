//! Web search through a SearXNG instance (`GET <base>/search?q=...&format=json`). The
//! instance must have the `json` output format enabled in its `search.formats` setting.

use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use cloud_llm_client::{WebSearchResponse, WebSearchResult};
use futures::AsyncReadExt as _;
use gpui::{App, AppContext as _, Task};
use http_client::{AsyncBody, HttpClient, Method, Request};
use serde::Deserialize;
use url::Url;
use web_search::{WebSearchProvider, WebSearchProviderId};

pub const SEARXNG_WEB_SEARCH_PROVIDER_ID: &str = "searxng";

const MAX_RESULTS: usize = 10;

pub struct SearxngWebSearchProvider {
    http_client: Arc<dyn HttpClient>,
    base_url: Url,
}

impl SearxngWebSearchProvider {
    pub fn new(http_client: Arc<dyn HttpClient>, base_url: Url) -> Self {
        Self {
            http_client,
            base_url,
        }
    }
}

/// Whether a search backend may be at `url`: `https`, or `http` on a loopback address.
pub fn is_allowed_url(url: &Url) -> bool {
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

fn search_url(base_url: &Url, query: &str) -> Url {
    let mut url = base_url.clone();
    let path = format!("{}/search", url.path().trim_end_matches('/'));
    url.set_path(&path);
    url.query_pairs_mut()
        .clear()
        .append_pair("q", query)
        .append_pair("format", "json");
    url
}

#[derive(Deserialize)]
struct SearxngResponse {
    #[serde(default)]
    results: Vec<SearxngResult>,
}

#[derive(Deserialize)]
struct SearxngResult {
    #[serde(default)]
    title: String,
    url: String,
    #[serde(default)]
    content: String,
}

fn parse_response(body: &[u8]) -> Result<WebSearchResponse> {
    let response: SearxngResponse =
        serde_json::from_slice(body).context("parsing the SearXNG response")?;
    Ok(WebSearchResponse {
        results: response
            .results
            .into_iter()
            .take(MAX_RESULTS)
            .map(|result| WebSearchResult {
                title: result.title,
                url: result.url,
                text: result.content,
            })
            .collect(),
    })
}

impl WebSearchProvider for SearxngWebSearchProvider {
    fn id(&self) -> WebSearchProviderId {
        WebSearchProviderId(SEARXNG_WEB_SEARCH_PROVIDER_ID.into())
    }

    fn search(&self, query: String, cx: &mut App) -> Task<Result<WebSearchResponse>> {
        let http_client = self.http_client.clone();
        let url = search_url(&self.base_url, &query);
        cx.background_spawn(async move {
            let request = Request::builder()
                .method(Method::GET)
                .uri(url.as_str())
                .header("Accept", "application/json")
                .body(AsyncBody::empty())?;
            let mut response = http_client.send(request).await?;
            let mut body = Vec::new();
            response.body_mut().read_to_end(&mut body).await?;
            if !response.status().is_success() {
                return Err(anyhow!(
                    "SearXNG returned HTTP {} (is the json format enabled?)",
                    response.status().as_u16()
                ));
            }
            parse_response(&body)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use http_client::{FakeHttpClient, Response};
    use parking_lot::Mutex;

    #[test]
    fn query_is_encoded_and_the_base_path_kept() {
        let base: Url = "https://search.example.org/searx/".parse().unwrap();
        assert_eq!(
            search_url(&base, "rust & zed").as_str(),
            "https://search.example.org/searx/search?q=rust+%26+zed&format=json"
        );
        let base: Url = "http://localhost:8080".parse().unwrap();
        assert_eq!(
            search_url(&base, "x").as_str(),
            "http://localhost:8080/search?q=x&format=json"
        );
    }

    #[test]
    fn only_https_or_loopback_backends_are_allowed() {
        let allowed = |url: &str| is_allowed_url(&url.parse().unwrap());
        assert!(allowed("https://search.example.org"));
        assert!(allowed("http://localhost:8080"));
        assert!(allowed("http://127.0.0.1:8080"));
        assert!(allowed("http://[::1]:8080"));
        assert!(!allowed("http://search.example.org"));
        assert!(!allowed("ftp://localhost"));
    }

    #[test]
    fn results_are_mapped_and_capped() {
        let results: Vec<_> = (0..15)
            .map(|i| serde_json::json!({"title": format!("t{i}"), "url": format!("https://e.test/{i}"), "content": format!("c{i}")}))
            .collect();
        let body = serde_json::json!({ "query": "q", "results": results }).to_string();
        let response = parse_response(body.as_bytes()).unwrap();
        assert_eq!(response.results.len(), MAX_RESULTS);
        assert_eq!(response.results[0].title, "t0");
        assert_eq!(response.results[0].text, "c0");
        assert_eq!(response.results[0].url, "https://e.test/0");
        assert!(parse_response(b"<html>").is_err());
        assert!(parse_response(b"{}").unwrap().results.is_empty());
    }

    #[gpui::test]
    async fn search_requests_the_json_endpoint(cx: &mut TestAppContext) {
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let http_client = FakeHttpClient::create({
            let requests = requests.clone();
            move |request| {
                let requests = requests.clone();
                async move {
                    requests.lock().push(request.uri().to_string());
                    Ok(Response::builder().status(200).body(
                        r#"{"results":[{"title":"Zed","url":"https://zed.dev","content":"An editor"}]}"#
                            .into(),
                    )?)
                }
            }
        });
        let provider =
            SearxngWebSearchProvider::new(http_client, "http://127.0.0.1:8080".parse().unwrap());
        let response = cx
            .update(|cx| provider.search("zed editor".into(), cx))
            .await
            .unwrap();
        assert_eq!(response.results.len(), 1);
        assert_eq!(response.results[0].text, "An editor");
        assert_eq!(
            requests.lock().as_slice(),
            ["http://127.0.0.1:8080/search?q=zed+editor&format=json"]
        );
    }

    #[gpui::test]
    async fn http_errors_are_reported(cx: &mut TestAppContext) {
        let http_client = FakeHttpClient::create(|_| async {
            Ok(Response::builder().status(403).body("forbidden".into())?)
        });
        let provider =
            SearxngWebSearchProvider::new(http_client, "http://127.0.0.1:8080".parse().unwrap());
        let error = cx
            .update(|cx| provider.search("q".into(), cx))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("HTTP 403"), "{error}");
    }
}
