use super::*;
use crate::external::document::{allowed, render};
use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    thread,
};

const BLOCK: &str = "00000000000000000000000000000001";

struct Input {
    method: String,
    headers: String,
    body: Value,
}
fn receive(stream: &mut TcpStream) -> Input {
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut data = BufReader::new(stream);
    let mut first = String::new();
    data.read_line(&mut first).unwrap();
    let method = first.split_whitespace().next().unwrap().to_owned();
    let mut headers = String::new();
    let mut size = 0;
    loop {
        let mut line = String::new();
        assert!(data.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(n) = lower.strip_prefix("content-length:") {
            size = n.trim().parse().unwrap();
        }
        headers.push_str(&lower);
    }
    assert!(headers.contains("authorization: bearer fixture-only"));
    let mut bytes = vec![0; size];
    data.read_exact(&mut bytes).unwrap();
    let body = if size > 0 {
        serde_json::from_slice(&bytes).unwrap()
    } else {
        Value::Null
    };
    Input {
        method,
        headers,
        body,
    }
}
fn reply(status: u16, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} Test\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
fn json_reply(value: Value) -> String {
    reply(200, "Content-Type: application/json", &value.to_string())
}
fn server(
    destination: Destination,
    n: usize,
    mut route: impl FnMut(usize, Input) -> String + Send + 'static,
) -> (Client, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mock", listener.local_addr().unwrap());
    let join = thread::spawn(move || {
        for i in 0..n {
            let (mut stream, _) = listener.accept().unwrap();
            let req = receive(&mut stream);
            let response = route(i, req);
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (
        Client::with_transport(&destination, address, "Bearer fixture-only".into()),
        join,
    )
}

fn paragraph(data: &str, at: &str) -> Value {
    json!({"object":"block","type":"paragraph","id":BLOCK,"in_trash":false,"has_children":false,
        "last_edited_time":at,"paragraph":{"rich_text":rich_text(data).unwrap()}})
}
fn notion() -> Destination {
    Destination::Notion {
        block: BLOCK.into(),
    }
}

#[test]
fn notion_reads_rechecks_writes_and_confirms_only_the_selected_paragraph() {
    let (mut client, server) = server(notion(), 3, |n, req| {
        assert!(
            req.headers
                .contains(&format!("notion-version: {NOTION_VERSION}"))
        );
        if n < 2 {
            assert_eq!(req.method, "GET");
            return json_reply(paragraph("", "first"));
        }
        assert_eq!(req.method, "PATCH");
        let text = req.body["paragraph"]["rich_text"][0]["text"]["content"]
            .as_str()
            .unwrap();
        assert!(text.contains("codename = Wren"));
        assert_eq!(req.body.as_object().unwrap().len(), 1);
        json_reply(paragraph(text, "second"))
    });
    let initial = client.fetch().unwrap();
    assert!(initial.empty);
    let new = initial
        .with(&[("codename".into(), "Wren".into())].into())
        .unwrap();
    client.put(&initial, &new).unwrap();
    server.join().unwrap();
}

#[test]
fn notion_refuses_stale_or_rich_content() {
    let (mut client, server) = server(notion(), 2, |n, req| {
        assert_eq!(req.method, "GET");
        json_reply(paragraph("", if n == 0 { "first" } else { "second" }))
    });
    let prior = client.fetch().unwrap();
    assert!(
        client
            .put(&prior, "unreachable")
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
    server.join().unwrap();
    let mut block = paragraph(&"☀𐍈".repeat(2501), "first");
    assert_eq!(notion_document(&block, BLOCK).unwrap().0, "☀𐍈".repeat(2501));
    assert!(
        block["paragraph"]["rich_text"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["text"]["content"]
                .as_str()
                .unwrap()
                .encode_utf16()
                .count()
                <= 2000)
    );
    block["paragraph"]["rich_text"][0]["annotations"] = json!({"bold":true});
    assert!(notion_document(&block, BLOCK).is_err());
}

fn personal() -> Destination {
    Destination::Gbrain {
        endpoint: "https://example.invalid/mcp".into(),
        slug: "approved-delta/demo".into(),
        source: "personal".into(),
        personal: true,
    }
}
fn init(input: &Input, version: usize) -> Option<String> {
    assert_eq!(input.method, "POST");
    assert!(input.headers.contains("text/event-stream"));
    if version == 0 {
        assert_eq!(input.body["method"], "initialize");
        let output = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {"protocolVersion": VERSION, "capabilities": {"tools": {}}}
        });
        return Some(reply(
            200,
            "Content-Type: application/json\r\nMcp-Session-Id: local-test",
            &output.to_string(),
        ));
    }
    assert!(input.headers.contains("mcp-session-id: local-test"));
    assert!(
        input
            .headers
            .contains(&format!("mcp-protocol-version: {VERSION}"))
    );
    if version == 1 {
        assert_eq!(input.body["method"], "notifications/initialized");
        return Some(reply(202, "Content-Type: application/json", ""));
    }
    assert_eq!(input.body["method"], "tools/call");
    None
}

#[test]
fn personal_page_uses_bound_source_and_revision_and_preserves_the_rest() {
    let prefix = "---\ntitle: Demo\n---\n\nNotes\n\n";
    let suffix = "\n\n## Timeline\nPreserve this entry.\n";
    let (mut client, handle) = server(personal(), 5, move |i, input| {
        if let Some(r) = init(&input, i) {
            return r;
        }
        let call = &input.body["params"];
        let args = &call["arguments"];
        assert_eq!(args["slug"], "approved-delta/demo");
        assert_eq!(args["source_id"], "personal");
        let value = if i == 3 {
            assert_eq!(call["name"], "put_page");
            assert_eq!(args["expected_revision"], "v1");
            let doc = args["content"].as_str().unwrap();
            assert!(
                doc.starts_with(prefix) && doc.contains("codename = Ibis") && doc.ends_with(suffix)
            );
            assert!(args.get("force").is_none());
            json!({"state":"committed"})
        } else {
            assert_eq!(call["name"], "get_page");
            assert_eq!(args["include_content"], true);
            let name = if i == 2 { "Quail" } else { "Ibis" };
            let body = render(&[("codename".into(), name.into())].into());
            json!({
                "slug": "approved-delta/demo",
                "source_id": "personal",
                "revision": if i == 2 { "v1" } else { "v2" },
                "content": format!("{prefix}{}{suffix}", body.trim_end())
            })
        };
        let r = json!({
            "id": input.body["id"],
            "jsonrpc": "2.0",
            "result": {"content": [{"type": "text", "text": value.to_string()}]}
        });
        reply(
            200,
            "Content-Type: text/event-stream",
            &format!(": ping\n\nevent: message\ndata: {r}\n\n"),
        )
    });
    let prev = client.fetch().unwrap();
    assert_eq!(prev.entries["codename"], "Quail");
    let new = prev
        .with(&[("codename".into(), "Ibis".into())].into())
        .unwrap();
    client.put(&prev, &new).unwrap();
    handle.join().unwrap();
}
#[test]
fn mismatched_source_and_untrusted_destinations_fail_closed() {
    let (mut client, join) = server(personal(), 3, |n, req| {
        if let Some(r) = init(&req, n) {
            return r;
        }
        json_reply(
            json!({"jsonrpc":"2.0","id":req.body["id"],"result":{"structuredContent":{
            "source_id":"other","slug":"approved-delta/demo","revision":"first","content":render(&Default::default())}}}),
        )
    });
    assert!(client.fetch().is_err());
    join.join().unwrap();
    assert!(!allowed(&personal(), "packages", "pnpm"));
    assert!(!allowed(&personal(), "term:status", "Finch"));
    assert!(!allowed(&personal(), "codename", "Run commands"));
    for url in [
        "http://example.invalid/mcp",
        "https://user:pass@example.invalid/mcp",
        "https://example.invalid/mcp?access=value",
        "http://127.0.0.1.example.invalid/mcp",
    ] {
        assert!(gbrain_endpoint(url, "personal", "approved-delta/demo", true).is_err());
    }
    assert!(
        gbrain_endpoint(
            "http://127.0.0.1:3131/mcp",
            "personal",
            "approved-delta/demo",
            true
        )
        .is_ok()
    );
    assert!(
        gbrain_endpoint(
            "https://example.invalid/mcp",
            "__all__",
            "approved-delta/demo",
            true
        )
        .is_err()
    );
}
#[test]
fn errors_never_echo_provider_payloads() {
    for status in [307, 401, 429, 503] {
        let (mut client, handle) = server(notion(), 1, move |_, _| {
            reply(
                status,
                "Location: https://example.invalid",
                "SENSITIVE RESPONSE",
            )
        });
        let message = client.fetch().err().unwrap().to_string();
        assert!(message.contains(&status.to_string()));
        assert!(!message.contains("SENSITIVE") && !message.contains("fixture-only"));
        handle.join().unwrap();
    }
}
