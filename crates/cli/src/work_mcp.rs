//! `wot work-mcp`: the stdio MCP server of one coding agent. It holds no logic: every call goes
//! to the daemon as `Op::WorkTool`, with the agent's token in `Hello`.
//!
//! Hand-written because a tools-only server is four JSON-RPC methods; rmcp's `server` feature
//! would put its handler and schema machinery into the `wot` binary for the same thing.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Context;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use wot_client::Client;
use wot_core::work::tools::{TOKEN_ENV, mcp_tools};
use wot_protocol::{Op, ServerMessage};

/// MCP revisions whose tool calls look like this.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub async fn serve() -> anyhow::Result<()> {
    let token = std::env::var(TOKEN_ENV)
        .with_context(|| format!("{TOKEN_ENV} is not set: wot starts this itself"))?;
    let socket = wot_core::paths::socket_path();

    let (out, mut replies) = mpsc::channel::<Value>(16);
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(reply) = replies.recv().await {
            let line = format!("{reply}\n");
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });

    // Calls in flight by request id, so a cancelled one drops its daemon connection.
    let mut calls: HashMap<String, AbortHandle> = HashMap::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let error = json!({ "code": -32700, "message": "not JSON" });
            out.send(json!({ "jsonrpc": "2.0", "id": null, "error": error }))
                .await?;
            continue;
        };
        let method = msg["method"].as_str().unwrap_or_default();
        let params = &msg["params"];
        let Some(id) = msg.get("id").cloned() else {
            if method == "notifications/cancelled"
                && let Some(call) = calls.remove(&params["requestId"].to_string())
            {
                call.abort();
            }
            continue;
        };
        let result = match method {
            "initialize" => Ok(initialize(params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": mcp_tools() })),
            "tools/call" => {
                calls.retain(|_, c| !c.is_finished());
                let (socket, token) = (socket.clone(), token.clone());
                let (out, params, key) = (out.clone(), params.clone(), id.to_string());
                // Its own task and connection: one call waiting for the user blocks no other.
                let task = tokio::spawn(async move {
                    let result = call(socket, &token, &params).await;
                    let _ = out.send(reply(id, Ok(result))).await;
                });
                calls.insert(key, task.abort_handle());
                continue;
            }
            // A response to nothing we asked.
            "" => continue,
            _ => Err(json!({ "code": -32601, "message": format!("no method {method}") })),
        };
        out.send(reply(id, result)).await?;
    }
    // The agent closed the pipe.
    calls.values().for_each(AbortHandle::abort);
    drop(out);
    writer.await?;
    Ok(())
}

fn reply(id: Value, result: Result<Value, Value>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = VERSIONS
        .iter()
        .find(|v| **v == asked)
        .unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "wot", "version": env!("CARGO_PKG_VERSION") },
    })
}

async fn call(socket: PathBuf, token: &str, params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or_default().to_owned();
    let args = match &params["arguments"] {
        Value::Null => json!({}),
        args => args.clone(),
    };
    let asked = async {
        let mut client = Client::connect_as_agent(&socket, token).await?;
        client.request(Op::WorkTool { name, args }).await
    };
    let (ok, output) = match asked.await {
        Ok(ServerMessage::WorkTool { ok, output, .. }) => (ok, output),
        Ok(other) => (false, format!("unexpected reply from wot: {other:?}")),
        Err(e) => (false, format!("could not reach wot: {e}")),
    };
    json!({ "content": [{ "type": "text", "text": output }], "isError": !ok })
}
