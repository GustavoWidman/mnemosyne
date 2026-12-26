//! The memory through MCP: a real server on an ephemeral port and the SDK's own client, from
//! initialize to every tool, and who the gate lets call which.

mod common;

use std::time::Duration;

use common::{AGENT, Server, ok, writers};
use mnemosyne::auth::Access;
use mnemosyne::core::{Voice, instructions};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};

type Client = RunningService<RoleClient, ()>;

async fn connect(server: &Server, bank: &str, token: Option<&str>) -> Result<Client, String> {
    let mut config =
        StreamableHttpClientTransportConfig::with_uri(format!("{}/mcp/{bank}", server.url));
    if let Some(token) = token {
        config = config.auth_header(token);
    }
    let transport = StreamableHttpClientTransport::from_config(config);
    ().serve(transport).await.map_err(|error| error.to_string())
}

/// A client on `bank` that sends the server's token, after creating the bank.
async fn agent(server: &Server, bank: &str) -> Client {
    ok(server.client(bank).init().unwrap());
    connect(server, bank, Some(&server.token)).await.unwrap()
}

async fn call(client: &Client, tool: &'static str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments are an object");
    };
    let params = CallToolRequestParams::new(tool).with_arguments(arguments);
    client.call_tool(params).await.unwrap()
}

fn text(result: &CallToolResult) -> String {
    let texts: Vec<&str> = result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|block| block.text.as_str())
        .collect();
    texts.join("\n")
}

/// The reply to a call that succeeded.
async fn answer(client: &Client, tool: &'static str, arguments: Value) -> String {
    let result = call(client, tool, arguments).await;
    assert_eq!(result.is_error, Some(false), "{}", text(&result));
    text(&result)
}

/// The refusal a call came back with, as a tool error.
async fn refusal(client: &Client, tool: &'static str, arguments: Value) -> String {
    let result = call(client, tool, arguments).await;
    assert_eq!(result.is_error, Some(true), "{}", text(&result));
    text(&result)
}

#[tokio::test]
async fn initialize_hands_over_the_instructions_and_the_tools() {
    let server = Server::start(Duration::ZERO);
    let client = agent(&server, "bank").await;

    let info = client.peer_info().unwrap();
    let expected = instructions(&Voice::Mcp);
    assert_eq!(info.instructions.as_deref(), Some(expected.as_str()));
    assert_eq!(info.server_info.as_ref().unwrap().name, "mnemosyne");

    let mut tools: Vec<(String, Vec<String>)> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| {
            let properties = tool
                .input_schema
                .get("properties")
                .and_then(Value::as_object);
            let mut arguments: Vec<String> = properties
                .into_iter()
                .flatten()
                .map(|p| p.0.clone())
                .collect();
            arguments.sort();
            (tool.name.into_owned(), arguments)
        })
        .collect();
    tools.sort();
    let expected: Vec<(String, Vec<String>)> = [
        ("nap", &["block", "text"][..]),
        ("news", &["since"]),
        ("note", &["text"]),
        (
            "recall",
            &["by", "limit", "project", "query", "since", "until"],
        ),
        ("wake", &["mark", "part"]),
        ("zoom", &["range"]),
    ]
    .into_iter()
    .map(|(name, args)| {
        (
            name.to_owned(),
            args.iter().map(|a| a.to_string()).collect(),
        )
    })
    .collect();
    assert_eq!(tools, expected);
}

#[tokio::test]
async fn a_note_then_a_wake_reads_the_memory_with_follow_ups_as_tool_calls() {
    let server = Server::start(Duration::ZERO);
    let client = agent(&server, "bank").await;

    let empty = answer(&client, "wake", json!({})).await;
    assert!(empty.ends_with("note(text=\"<one line>\")"), "{empty}");
    for n in 0..3 {
        let saved = answer(&client, "note", json!({ "text": format!("memory {n}") })).await;
        assert!(saved.starts_with(&format!("Saved as #{n}.")), "{saved}");
    }
    let two = answer(&client, "note", json!({ "text": "memory 3\n\nmemory 4\n" })).await;
    assert!(
        two.starts_with("Saved as #3 and #4."),
        "a memory a line: {two}"
    );
    assert_eq!(
        writers(&server.database),
        [AGENT; 5],
        "the token's name is the source"
    );
    ok(server
        .client("bank")
        .config(&["part_lines=2".to_owned()])
        .unwrap());

    let first = answer(&client, "wake", json!({})).await;
    assert!(first.contains("part 1 of 3"), "{first}");
    assert!(first.ends_with("Read on: wake(part=2, mark=5)"), "{first}");
    let second = answer(&client, "wake", json!({ "part": 2, "mark": 5 })).await;
    assert!(second.contains("#2 "), "{second}");
    assert!(
        second.ends_with("Read on: wake(part=3, mark=5)"),
        "{second}"
    );
    let last = answer(&client, "wake", json!({ "part": 3, "mark": 5 })).await;
    assert!(last.contains("#4 "), "{last}");
    assert!(last.contains("End of memory."), "{last}");
    assert!(
        last.ends_with("Save it: nap(block=\"0-1\", text=\"<one line>\")"),
        "{last}"
    );
}

#[tokio::test]
async fn nap_hands_out_a_compression_saves_it_once_and_wants_both_arguments() {
    let server = Server::start(Duration::ZERO);
    let client = agent(&server, "bank").await;
    for n in 0..2 {
        answer(&client, "note", json!({ "text": format!("memory {n}") })).await;
    }

    let prompt = answer(&client, "nap", json!({})).await;
    assert!(
        prompt.starts_with("Compress #0-1 into one line"),
        "{prompt}"
    );
    let half = refusal(&client, "nap", json!({ "block": "0-1" })).await;
    assert!(half.ends_with("nap()"), "{half}");

    let summary = json!({ "block": "0-1", "text": "memories 0 and 1" });
    let saved = answer(&client, "nap", summary.clone()).await;
    assert!(saved.starts_with("Saved the summary of #0-1."), "{saved}");
    let again = refusal(&client, "nap", summary).await;
    assert_eq!(
        again,
        "#0-1 already has a summary. Get the next block: nap()"
    );
}

#[tokio::test]
async fn zoom_and_recall_answer_and_a_refusal_is_a_tool_error() {
    let server = Server::start(Duration::ZERO);
    let client = agent(&server, "bank").await;
    for text in ["the cache lives on coeus", "phoebe pages on failure"] {
        answer(&client, "note", json!({ "text": text })).await;
    }

    let zoom = answer(&client, "zoom", json!({ "range": "0-1" })).await;
    assert_eq!(zoom.lines().count(), 2, "{zoom}");
    assert!(zoom.contains("the cache lives on coeus"), "{zoom}");
    let recall = answer(&client, "recall", json!({ "query": "PHOEBE" })).await;
    assert!(recall.contains("#1 "), "{recall}");
    assert!(!recall.contains("#0 "), "{recall}");

    let outside = refusal(&client, "zoom", json!({ "range": "8-15" })).await;
    assert!(outside.ends_with("Read it: wake()"), "{outside}");
    let news = answer(&client, "news", json!({ "since": 1 })).await;
    assert!(news.contains("#1 ") && !news.contains("#0 "), "{news}");

    let typo = connect(&server, "typo", Some(&server.token)).await.unwrap();
    let missing = refusal(&typo, "wake", json!({})).await;
    assert!(missing.ends_with("create it: mnem init"), "{missing}");
}

#[tokio::test]
async fn a_password_server_lets_in_a_token_and_nothing_else() {
    let server = Server::start(Duration::ZERO);
    ok(server.client("bank").init().unwrap());

    for token in [None, Some("wrong")] {
        let error = connect(&server, "bank", token).await.unwrap_err();
        assert!(error.contains("Auth required"), "a 401: {error}");
    }

    let client = connect(&server, "bank", Some(&server.token)).await.unwrap();
    answer(&client, "note", json!({ "text": "let in" })).await;
    answer(&client, "wake", json!({})).await;
}

#[tokio::test]
async fn a_public_server_lets_anyone_read_and_refuses_their_writes() {
    let server = Server::with(Duration::ZERO, Access::Public, None);
    let owner = agent(&server, "bank").await;
    for n in 0..2 {
        answer(&owner, "note", json!({ "text": format!("memory {n}") })).await;
    }

    let anyone = connect(&server, "bank", None).await.unwrap();
    let read = answer(&anyone, "wake", json!({})).await;
    assert!(
        read.ends_with("End of memory."),
        "never handed a compression: {read}"
    );
    answer(&anyone, "zoom", json!({ "range": "0-1" })).await;
    answer(&anyone, "recall", json!({ "query": "memory" })).await;

    let note = refusal(&anyone, "note", json!({ "text": "anonymous" })).await;
    assert!(
        note.starts_with("This memory server needs a token."),
        "{note}"
    );
    refusal(&anyone, "nap", json!({})).await;
    let summary = json!({ "block": "0-1", "text": "anonymous summary" });
    refusal(&anyone, "nap", summary).await;
    assert_eq!(
        writers(&server.database),
        [AGENT; 2],
        "nothing anonymous was written"
    );
}
