//! The hub against a fake stdio MCP server (needs `python3`; skipped without it).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wot_core::mcp::config::{Layout, ServerConfig};
use wot_core::mcp::hub::{Health, Hub};
use wot_core::vault::{Policy, Vault};

fn have_python() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok()
}

struct Env {
    root: PathBuf,
    layout: Layout,
    hub: Arc<Hub>,
    vault: Arc<Vault>,
}

impl Env {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("wot-hub-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let layout = Layout {
            config_dir: root.join("config"),
            wot_dir: root.join("mcp"),
        };
        let vault = Arc::new(Vault::open(root.join("vault")));
        let hub = Hub::new(vault.clone(), layout.clone());
        Self {
            root,
            layout,
            hub,
            vault,
        }
    }
    fn fake(&self, env: &[(&str, &str)]) -> ServerConfig {
        ServerConfig {
            command: Some("python3".into()),
            args: vec![format!("{}/tests/fake_mcp.py", env!("CARGO_MANIFEST_DIR"))],
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            enabled: true,
            ..ServerConfig::default()
        }
    }
    fn ws(&self) -> PathBuf {
        self.root.clone()
    }
    async fn ensure(&self, bot: &str) {
        self.hub
            .ensure(bot, &self.ws(), Duration::from_secs(20))
            .await;
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.hub.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn names(hub: &Hub, bot: &str) -> Vec<String> {
    hub.snapshot(bot).into_iter().map(|t| t.name).collect()
}

#[tokio::test]
async fn global_and_per_wot_servers_apply_and_edits_take_effect_at_once() {
    if !have_python() {
        return;
    }
    let e = Env::new("scopes");
    e.layout
        .upsert(
            wot_core::mcp::config::Scope::Global,
            "ada",
            "fake",
            e.fake(&[]),
        )
        .unwrap();
    e.ensure("ada").await;
    let n = names(&e.hub, "ada");
    assert_eq!(n[0], "mcp__fake__echo");
    assert_eq!(n.len(), 4);
    // another wot gets the global server too, with its own process
    e.ensure("bob").await;
    assert_eq!(names(&e.hub, "bob").len(), 4);
    // untrusted: the server's own read-only claim does not skip approval
    assert!(e.hub.snapshot("ada").iter().all(|t| !t.read_only));

    // a per-wot server appears without any restart
    e.layout
        .upsert(
            wot_core::mcp::config::Scope::Wot,
            "ada",
            "mine",
            e.fake(&[]),
        )
        .unwrap();
    e.ensure("ada").await;
    assert_eq!(names(&e.hub, "ada").len(), 8);
    assert_eq!(names(&e.hub, "bob").len(), 4, "bob is unaffected");

    // ada opts out of the global one
    let off = ServerConfig {
        enabled: false,
        ..ServerConfig::default()
    };
    e.layout
        .upsert_raw(wot_core::mcp::config::Scope::Wot, "ada", "fake", off)
        .unwrap();
    e.ensure("ada").await;
    let n = names(&e.hub, "ada");
    assert!(n.iter().all(|x| x.starts_with("mcp__mine__")) && n.len() == 4);
}

#[tokio::test]
async fn trusted_servers_can_mark_tools_read_only() {
    if !have_python() {
        return;
    }
    let e = Env::new("trust");
    let mut cfg = e.fake(&[]);
    cfg.trust_read_only = true;
    e.layout
        .upsert(wot_core::mcp::config::Scope::Wot, "ada", "t", cfg)
        .unwrap();
    e.ensure("ada").await;
    let tools = e.hub.snapshot("ada");
    assert!(tools.iter().find(|t| t.remote == "echo").unwrap().read_only);
    assert!(!tools.iter().find(|t| t.remote == "fail").unwrap().read_only);
}

#[tokio::test]
async fn secrets_come_from_the_vault_and_a_missing_one_is_reported() {
    if !have_python() {
        return;
    }
    let e = Env::new("secrets");
    e.vault
        .set("ada", "TOKEN", "tok-123", &Policy::default(), 1)
        .unwrap();
    e.layout
        .upsert(
            wot_core::mcp::config::Scope::Wot,
            "ada",
            "ok",
            e.fake(&[("FAKE_MCP_SECRET", "{{secret:TOKEN}}")]),
        )
        .unwrap();
    e.layout
        .upsert(
            wot_core::mcp::config::Scope::Wot,
            "ada",
            "nope",
            e.fake(&[("FAKE_MCP_SECRET", "{{secret:MISSING}}")]),
        )
        .unwrap();
    e.ensure("ada").await;
    let out = e
        .hub
        .call(
            "ada",
            &e.ws(),
            "ok",
            "env",
            json!({"name": "FAKE_MCP_SECRET"}),
        )
        .await
        .unwrap();
    assert_eq!(out.text, "tok-123");
    let st = e.hub.status("ada");
    let nope = st.iter().find(|s| s.name == "nope").unwrap();
    assert!(
        matches!(&nope.health, Health::Failed(m) if m.contains("MISSING")),
        "{nope:?}"
    );
    // the broken server does not take the working one down
    assert_eq!(names(&e.hub, "ada").len(), 4);
    // and another wot cannot read ada's secret through the same config
    e.layout
        .upsert(
            wot_core::mcp::config::Scope::Wot,
            "bob",
            "steal",
            e.fake(&[("FAKE_MCP_SECRET", "{{secret:TOKEN}}")]),
        )
        .unwrap();
    e.ensure("bob").await;
    assert!(e.hub.snapshot("bob").is_empty());
}

#[tokio::test]
async fn a_server_that_adds_tools_is_picked_up() {
    if !have_python() {
        return;
    }
    let e = Env::new("grow");
    e.layout
        .upsert(wot_core::mcp::config::Scope::Wot, "ada", "g", e.fake(&[]))
        .unwrap();
    e.ensure("ada").await;
    assert_eq!(names(&e.hub, "ada").len(), 4);
    e.hub
        .call("ada", &e.ws(), "g", "grow", json!({}))
        .await
        .unwrap();
    for _ in 0..50 {
        e.ensure("ada").await;
        if names(&e.hub, "ada").len() == 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(names(&e.hub, "ada").contains(&"mcp__g__bonus".to_string()));
}

#[tokio::test]
async fn snapshot_arc_is_cached_until_the_tool_list_changes() {
    if !have_python() {
        return;
    }
    let e = Env::new("cache");
    e.layout
        .upsert(wot_core::mcp::config::Scope::Wot, "ada", "g", e.fake(&[]))
        .unwrap();
    e.ensure("ada").await;
    let first = e.hub.snapshot_arc("ada");
    let hash = e.hub.snapshot_hash("ada");
    let generation = e.hub.generation("ada");
    // Unchanged: same allocation, same hash, no recomputation.
    assert!(Arc::ptr_eq(&first, &e.hub.snapshot_arc("ada")));
    assert_eq!(e.hub.snapshot_hash("ada"), hash);
    assert_eq!(first.len(), 4);

    // The server grows its tool list (`tools/list_changed`): a new Arc with
    // a new hash replaces the cached one.
    e.hub
        .call("ada", &e.ws(), "g", "grow", json!({}))
        .await
        .unwrap();
    for _ in 0..50 {
        e.ensure("ada").await;
        if e.hub.snapshot_arc("ada").len() == 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let grown = e.hub.snapshot_arc("ada");
    assert_eq!(grown.len(), 5);
    assert!(
        !Arc::ptr_eq(&first, &grown),
        "changed list, new cache entry"
    );
    assert_ne!(e.hub.snapshot_hash("ada"), hash);
    assert!(e.hub.generation("ada") > generation);
}

#[tokio::test]
async fn allow_and_deny_filter_the_offered_tools() {
    if !have_python() {
        return;
    }
    let e = Env::new("filter");
    let mut cfg = e.fake(&[]);
    cfg.allow = vec!["echo".into(), "fail".into()];
    cfg.deny = vec!["fail".into()];
    e.layout
        .upsert(wot_core::mcp::config::Scope::Wot, "ada", "f", cfg)
        .unwrap();
    e.ensure("ada").await;
    assert_eq!(names(&e.hub, "ada"), ["mcp__f__echo"]);
}
