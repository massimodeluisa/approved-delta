use super::{Destination, document::Document};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, BufReader, Read},
    time::Duration,
};
use ureq::{
    Agent,
    http::{Request, Uri},
};

const VERSION: &str = "2025-11-25";
const NOTION_VERSION: &str = "2026-12-01";
const MAX_BODY: u64 = 2 * 1024 * 1024;

pub(super) struct Client {
    destination: Destination,
    http: Agent,
    url: String,
    secret: String,
    session: Option<String>,
    protocol: Option<String>,
    id: u64,
}

fn credential(name: &str) -> Result<String> {
    let token = env::var(name)
        .ok()
        .filter(|t| !t.is_empty() && t.len() <= 8192 && t.bytes().all(|b| b.is_ascii_graphic()))
        .with_context(|| format!("Set {name} in the calling process"))?;
    Ok(format!("Bearer {token}"))
}

fn gbrain_endpoint(endpoint: &str, source: &str, slug: &str, personal: bool) -> Result<()> {
    ensure!(personal, "A personal endpoint and source must be confirmed");
    let uri: Uri = endpoint
        .parse()
        .map_err(|_| anyhow::anyhow!("Invalid GBrain endpoint"))?;
    let local = matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"));
    ensure!(
        uri.host().is_some()
            && (uri.scheme_str() == Some("https") || local && uri.scheme_str() == Some("http"))
            && uri.query().is_none()
            && uri.path().ends_with("/mcp")
            && !endpoint.contains(['@', '#', '\\', '%']),
        "Use a personal HTTPS MCP URL without credentials or parameters. HTTP is limited to loopback"
    );
    ensure!(
        rx!(r"^[a-zA-Z0-9][a-zA-Z0-9_-]{0,79}$").is_match(source)
            && rx!(r"^approved-delta/[a-z0-9][a-z0-9-]{0,79}$").is_match(slug),
        "Choose one personal source and an approved-delta/<project> slug"
    );
    Ok(())
}

fn block_id(s: &str) -> Result<String> {
    ensure!(
        rx!(r"(?i)^(?:[a-f0-9]{32}|[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})$").is_match(s),
        "Expected a Notion block ID"
    );
    Ok(s.replace('-', "").to_ascii_lowercase())
}

fn read_response(mut response: ureq::http::Response<ureq::Body>, id: Option<u64>) -> Result<Value> {
    let stream = response
        .headers()
        .get("content-type")
        .is_some_and(|h| h.as_bytes().starts_with(b"text/event-stream"));
    if stream {
        let mut event = String::new();
        let limited = response.body_mut().as_reader().take(MAX_BODY);
        for row in BufReader::new(limited).lines() {
            let line = row.context("Interrupted event stream")?;
            if let Some(data) = line.strip_prefix("data:") {
                event.push_str(data.trim_start());
                event.push('\n');
            } else if line.is_empty() && !event.is_empty() {
                let value: Value = serde_json::from_str(&event).context("Invalid event stream")?;
                if id.is_some() && value["id"].as_u64() == id {
                    return Ok(value);
                }
                event.clear();
            }
        }
        bail!("The MCP stream ended before a matching response");
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|_| anyhow::anyhow!("Remote response was interrupted or too large"))?;
    serde_json::from_slice(&body).context("Invalid JSON response")
}

impl Client {
    pub fn new(d: &Destination) -> Result<Self> {
        let (url, secret) = match d {
            Destination::Notion { block } => {
                let id = block_id(block)?;
                (
                    format!("https://api.notion.com/v1/blocks/{id}"),
                    credential("APPROVED_DELTA_NOTION_TOKEN")?,
                )
            }
            Destination::Gbrain {
                endpoint,
                source,
                slug,
                personal,
            } => {
                gbrain_endpoint(endpoint, source, slug, *personal)?;
                (endpoint.clone(), credential("APPROVED_DELTA_GBRAIN_TOKEN")?)
            }
            _ => bail!("Expected a remote destination"),
        };
        Ok(Self::with_transport(d, url, secret))
    }

    fn with_transport(d: &Destination, url: String, secret: String) -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let http = Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(9)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self {
            destination: d.clone(),
            http,
            url,
            secret,
            session: None,
            protocol: None,
            id: 0,
        }
    }

    fn request(&mut self, method: &str, body: Option<Value>, id: Option<u64>) -> Result<Value> {
        let mut req = Request::builder()
            .method(method)
            .uri(&self.url)
            .header("authorization", &self.secret)
            .header("content-type", "application/json");
        if matches!(self.destination, Destination::Notion { .. }) {
            req = req.header("notion-version", NOTION_VERSION);
        } else {
            req = req.header("accept", "application/json, text/event-stream");
            if let Some(version) = &self.protocol {
                req = req.header("mcp-protocol-version", version)
            }
            if let Some(sid) = &self.session {
                req = req.header("mcp-session-id", sid)
            }
        }
        let data = body
            .map(|b| serde_json::to_vec(&b))
            .transpose()?
            .unwrap_or_default();
        let request = req
            .body(data)
            .map_err(|_| anyhow::anyhow!("Invalid remote request"))?;
        let response = self.http.run(request).map_err(|_| {
            anyhow::anyhow!(
                "Memory service unavailable. Check the URL, network and TLS configuration"
            )
        })?;
        ensure!(
            response.status().is_success(),
            "Memory service returned HTTP {}",
            response.status().as_u16()
        );
        if method == "POST" && id.is_none() {
            return Ok(Value::Null);
        }
        if self.protocol.is_none()
            && method == "POST"
            && let Some(header) = response.headers().get("mcp-session-id")
        {
            let sid = header.to_str().context("Invalid session header")?;
            ensure!(
                !sid.is_empty() && sid.len() <= 2048 && sid.bytes().all(|b| b.is_ascii_graphic()),
                "Invalid session header"
            );
            self.session = Some(sid.to_owned());
        }
        read_response(response, id)
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let id = self.id;
        let reply = self.request(
            "POST",
            Some(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})),
            Some(id),
        )?;
        ensure!(
            reply["jsonrpc"] == "2.0"
                && reply["id"] == id
                && reply.get("error").is_none()
                && reply["result"].is_object(),
            "GBrain returned an invalid or unsuccessful response"
        );
        Ok(reply["result"].clone())
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Result<Value> {
        if self.protocol.is_none() {
            let init = self.rpc(
                "initialize",
                json!({"protocolVersion":VERSION,"capabilities":{},
                "clientInfo":{"name":"approved-delta","version":env!("CARGO_PKG_VERSION")}}),
            )?;
            let version = init["protocolVersion"]
                .as_str()
                .context("No MCP protocol version")?;
            ensure!(
                matches!(version, "2025-03-26" | "2025-06-18" | "2025-11-25")
                    && init["capabilities"]["tools"].is_object(),
                "This MCP service does not advertise compatible tools"
            );
            self.protocol = Some(version.to_owned());
            self.request(
                "POST",
                Some(json!({"jsonrpc":"2.0","method":"notifications/initialized"})),
                None,
            )?;
        }
        let response = self.rpc("tools/call", json!({"name":name,"arguments":arguments}))?;
        ensure!(
            response["isError"] != true,
            "GBrain declined {name}. Check source access, page existence and revision"
        );
        let record = if let Some(data) = response.get("structuredContent").filter(|v| v.is_object())
        {
            data.clone()
        } else {
            let text = response["content"][0]["text"]
                .as_str()
                .context("GBrain returned no structured result")?;
            serde_json::from_str(text).context("Invalid GBrain tool payload")?
        };
        ensure!(
            record.get("error").is_none() && record["ok"] != false && record["success"] != false,
            "GBrain rejected {name}"
        );
        Ok(record)
    }

    pub fn fetch(&mut self) -> Result<Document> {
        match self.destination.clone() {
            Destination::Notion { block } => {
                let response = self.request("GET", None, None)?;
                let (text, revision) = notion_document(&response, &block)?;
                Document::parse(&self.destination, text, revision)
            }
            Destination::Gbrain { source, slug, .. } => {
                let response = self.tool(
                    "get_page",
                    json!({"slug":slug,"source_id":source,"include_content":true}),
                )?;
                ensure!(
                    response["source_id"] == source
                        && response["slug"] == slug
                        && response["deleted_at"].is_null()
                        && response["resolved_slug"].as_str().is_none_or(|v| v == slug)
                        && response["content_truncated"] != true
                        && response["truncated"] != true,
                    "GBrain returned a different source or page, a deleted page or an incomplete page"
                );
                let revision = response["revision"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .context("Missing page revision")?;
                let text = response["content"]
                    .as_str()
                    .context("Missing canonical page content")?;
                Document::parse(&self.destination, text.to_owned(), revision.to_owned())
            }
            _ => bail!("Expected remote memory"),
        }
    }

    pub fn put(&mut self, previous: &Document, text: &str) -> Result<()> {
        match self.destination.clone() {
            Destination::Notion { block } => {
                // The block API has no revision parameter. Minimize the write window.
                let current = self.fetch()?;
                ensure!(
                    previous.original == current.original && previous.revision == current.revision,
                    "Notion changed during sync. Retry after reviewing the block"
                );
                let payload = json!({"paragraph":{"rich_text":rich_text(text)?}});
                let reply = self.request("PATCH", Some(payload), None)?;
                let (saved, _) = notion_document(&reply, &block)?;
                ensure!(
                    saved == text,
                    "Notion returned a different value after updating the block"
                );
            }
            Destination::Gbrain { source, slug, .. } => {
                let args = json!({"source_id":source,"slug":slug,"content":text,"expected_revision":previous.revision});
                let saved = self.tool("put_page", args)?;
                ensure!(
                    saved.get("state").is_none_or(|s| s == "committed"),
                    "GBrain has not confirmed the write"
                );
                let fresh = self.fetch()?;
                let wanted = Document::parse(&self.destination, text.to_owned(), String::new())?;
                ensure!(
                    fresh.entries == wanted.entries
                        && fresh.revision != previous.revision
                        && fresh.same_notes(&wanted),
                    "GBrain did not confirm the new page revision"
                );
            }
            _ => bail!("Expected remote memory"),
        }
        Ok(())
    }
}

fn notion_document(response: &Value, id: &str) -> Result<(String, String)> {
    ensure!(
        response["object"] == "block"
            && block_id(response["id"].as_str().unwrap_or(""))? == block_id(id)?
            && response["type"] == "paragraph"
            && response["in_trash"] != true
            && response["archived"] != true
            && response["has_children"] != true,
        "Choose an active, dedicated Notion paragraph without children"
    );
    let stamp = response["last_edited_time"]
        .as_str()
        .context("Missing Notion edit timestamp")?;
    let mut output = String::new();
    for part in response["paragraph"]["rich_text"]
        .as_array()
        .context("Missing Notion text")?
    {
        ensure!(
            part["type"] == "text"
                && part["text"]["link"].is_null()
                && part["href"].is_null()
                && part["annotations"]
                    .as_object()
                    .is_none_or(|obj| obj.values().all(|v| v == false || v == "default")),
            "Use plain text without links or formatting in the dedicated paragraph"
        );
        output.push_str(
            part["text"]["content"]
                .as_str()
                .context("Invalid text span")?,
        );
    }
    Ok((output, stamp.to_owned()))
}

fn rich_text(s: &str) -> Result<Vec<Value>> {
    let mut chunks = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let edge = rest.char_indices().nth(900).map_or(rest.len(), |(n, _)| n);
        let (part, remaining) = rest.split_at(edge);
        chunks.push(json!({"type":"text","text":{"content":part}}));
        rest = remaining;
    }
    ensure!(chunks.len() <= 100, "Document exceeds Notion block limits");
    Ok(chunks)
}

#[cfg(test)]
mod tests;
