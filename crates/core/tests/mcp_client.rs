//! The MCP client against a fake stdio server (needs `python3`; skipped without it).

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use wot_core::mcp::client::{Connection, Launch};

fn python() -> Option<&'static str> {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .ok()
        .map(|_| "python3")
}

fn launch(env: &[(&str, &str)]) -> Launch {
    Launch::Stdio {
        command: python().unwrap().into(),
        args: vec![format!("{}/tests/fake_mcp.py", env!("CARGO_MANIFEST_DIR"))],
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        cwd: None,
    }
}

#[tokio::test]
async fn lists_calls_and_notices_changes() {
    if python().is_none() {
        return;
    }
    let c = Connection::connect(launch(&[])).await.unwrap();
    let tools = c.list_tools().await.unwrap();
    let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["echo", "env", "fail", "grow"]);
    assert!(tools[0].read_only_hint && !tools[1].read_only_hint);
    assert_eq!(tools[0].schema["required"][0], "text");

    let ok = c
        .call("echo", json!({"text": "hi"}), Duration::from_secs(10))
        .await
        .unwrap();
    assert!(!ok.is_error);
    assert_eq!(ok.text, "hi");

    let bad = c
        .call("fail", json!({}), Duration::from_secs(10))
        .await
        .unwrap();
    assert!(bad.is_error);
    assert_eq!(bad.text, "boom");

    assert!(!c.take_changed());
    c.call("grow", json!({}), Duration::from_secs(10))
        .await
        .unwrap();
    for _ in 0..50 {
        if c.take_changed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(c.list_tools().await.unwrap().len(), 5);
    c.close().await;
}

#[tokio::test]
async fn child_gets_configured_env_but_not_the_daemons() {
    if python().is_none() {
        return;
    }
    // CARGO_MANIFEST_DIR is set in this test process by cargo, and is not on the allowlist.
    assert!(std::env::var("CARGO_MANIFEST_DIR").is_ok());
    let c = Connection::connect(launch(&[("FAKE_MCP_SECRET", "s3cret")]))
        .await
        .unwrap();
    let get = |name: &'static str| {
        let c = &c;
        async move {
            c.call("env", json!({"name": name}), Duration::from_secs(10))
                .await
                .unwrap()
                .text
        }
    };
    assert_eq!(get("FAKE_MCP_SECRET").await, "s3cret");
    assert_eq!(get("CARGO_MANIFEST_DIR").await, "unset");
    assert_ne!(get("PATH").await, "unset");
    c.close().await;
}

#[tokio::test]
async fn a_missing_program_is_a_clean_error() {
    let err = Connection::connect(Launch::Stdio {
        command: "definitely-not-a-real-program-xyz".into(),
        args: vec![],
        env: BTreeMap::new(),
        cwd: None,
    })
    .await
    .err()
    .expect("must fail");
    assert!(err.to_string().contains("cannot start"), "{err}");
}
