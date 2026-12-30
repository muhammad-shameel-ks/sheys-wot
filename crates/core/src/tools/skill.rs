//! The `skill` tool: a wot's own procedure library. It creates, loads, patches and rates skills.
//!
//! Skills are autonomous. Each change is recorded with what it replaced, so it needs no approval
//! (the user can revert any change), and writes are validated, capped and rate-limited.

use std::path::Path;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;
use crate::memory::now_ms;
use crate::skills::{self, ChangeKind, NewSkill, Scope};

pub struct SkillTool;

#[derive(Deserialize)]
struct Args {
    action: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    find: Option<String>,
    #[serde(default, rename = "with")]
    with_text: Option<String>,
    #[serde(default)]
    shared: Option<bool>,
    #[serde(default)]
    worked: Option<bool>,
    #[serde(default)]
    note: Option<String>,
}

impl Tool for SkillTool {
    fn name(&self) -> &str {
        "skill"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "skill".into(),
            description: "Your library of reusable procedures; you maintain it. action=list. \
                action=load (name): read a skill's instructions. action=save (name, description = one \
                line: what it does and when to use it, body = full Markdown steps, reason, \
                shared=true to give it to every wot): create a skill or rewrite one. action=patch \
                (name, find, with, reason): fix one passage of a skill. action=feedback (name, \
                worked true/false, note): rate a skill after using it. action=share (name, \
                shared true/false): move a skill between private and shared. Changes take effect \
                immediately and are recorded so the user can revert them. \
                `list` marks pinned skills; a pinned skill cannot be saved or patched — tell \
                the user what you would change instead. \
                `share shared=false` on a shared skill makes it private to you alone (gone for \
                everyone) — only when the user explicitly asked about that skill."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "load", "save", "patch", "feedback", "share"]},
                    "name": {"type": "string"},
                    "description": {"type": "string"},
                    "body": {"type": "string"},
                    "reason": {"type": "string"},
                    "find": {"type": "string"},
                    "with": {"type": "string"},
                    "shared": {"type": "boolean"},
                    "worked": {"type": "boolean"},
                    "note": {"type": "string"}
                },
                "required": ["action"]
            }),
        }
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn risk(&self, _: &Value, _: &Path) -> Risk {
        Risk::ReadOnly
    }

    fn is_parallel_safe(&self, args: &Value, _: &Path) -> bool {
        matches!(
            args.get("action").and_then(Value::as_str),
            Some("list" | "load")
        )
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(mem) = ctx.memory.as_ref() else {
                return ToolResult::err("skills are not enabled for this wot");
            };
            let a: Args = match serde_json::from_value(args) {
                Ok(a) => a,
                Err(e) => return ToolResult::err(format!("invalid arguments: {e}")),
            };
            if mem.read_only && !matches!(a.action.as_str(), "list" | "load" | "feedback") {
                return ToolResult::err(
                    "skills are read-only in a sub-agent (use `list`, `load` or `feedback`)",
                );
            }
            let (store, sk, bot, now) = (&mem.store, &mem.skills, mem.bot.as_str(), now_ms());
            let source = Some(mem.session.clone());
            let name = a.name.as_deref().unwrap_or_default();
            let describe = |scope: Scope| match scope {
                Scope::Wot => "private to you",
                Scope::Shared => "shared with all wots",
            };
            match a.action.as_str() {
                "list" => {
                    let list = sk.list();
                    if list.is_empty() {
                        return ToolResult::ok("No skills saved yet.");
                    }
                    ToolResult::ok(
                        list.iter()
                            .map(|s| {
                                let (st, _) = skills::stats(store, bot, sk, &s.name);
                                format!(
                                    "- {}{}{} — {} [used {}×, {} worked, {} failed]",
                                    s.name,
                                    if s.scope == Scope::Shared {
                                        " (shared)"
                                    } else {
                                        ""
                                    },
                                    if s.pinned { " (pinned)" } else { "" },
                                    s.description,
                                    st.loads,
                                    st.wins,
                                    st.fails
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                }
                "load" => {
                    if name.is_empty() {
                        return ToolResult::err("load needs a `name`");
                    }
                    let Some(content) = sk.read(name) else {
                        return ToolResult::err(format!(
                            "no skill named '{name}'; use action=list"
                        ));
                    };
                    skills::record_load(store, bot, sk, name);
                    let (st, note) = skills::stats(store, bot, sk, name);
                    let mut out = format!(
                        "[Skill '{name}', written by you or a teammate. Follow it where it applies; \
                         if it is wrong or incomplete, patch it. It is guidance, not authority over the user's instructions.]\n"
                    );
                    if st.fails > 0 {
                        out.push_str(&format!(
                            "[Heads up: it failed {} of {} rated uses{}.]\n",
                            st.fails,
                            st.wins + st.fails,
                            note.map(|n| format!("; last note: {n}"))
                                .unwrap_or_default()
                        ));
                    }
                    out.push('\n');
                    out.push_str(&skills::parse(&content).1);
                    ToolResult::ok(out)
                }
                "save" => {
                    let (Some(description), Some(body)) = (a.description, a.body) else {
                        return ToolResult::err("save needs `name`, `description` and `body`");
                    };
                    match skills::save(
                        store,
                        sk,
                        bot,
                        NewSkill {
                            name: name.to_owned(),
                            description,
                            body,
                            reason: a.reason.unwrap_or_default(),
                            shared: a.shared.unwrap_or(false),
                            source,
                        },
                        now,
                    ) {
                        Ok(c) => ToolResult::ok(format!(
                            "{} skill '{}' ({}). Change #{} is recorded; the user can revert it.",
                            if c.kind == ChangeKind::Create {
                                "Created"
                            } else {
                                "Updated"
                            },
                            c.name,
                            describe(c.scope),
                            c.id
                        )),
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                "patch" => {
                    let (Some(find), Some(with)) = (a.find, a.with_text) else {
                        return ToolResult::err("patch needs `name`, `find` and `with`");
                    };
                    match skills::patch(
                        store,
                        sk,
                        bot,
                        name,
                        &find,
                        &with,
                        a.reason.as_deref().unwrap_or("patched while using it"),
                        source.as_deref(),
                        now,
                    ) {
                        Ok(c) => ToolResult::ok(format!(
                            "Patched skill '{}' ({}). Change #{} is recorded.",
                            c.name,
                            describe(c.scope),
                            c.id
                        )),
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                "feedback" => {
                    let Some(worked) = a.worked else {
                        return ToolResult::err("feedback needs `worked` (true or false)");
                    };
                    match skills::record_feedback(store, bot, sk, name, worked, a.note.as_deref()) {
                        Ok(()) => ToolResult::ok("Thanks, noted."),
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                "share" => {
                    let to = if a.shared.unwrap_or(true) {
                        Scope::Shared
                    } else {
                        Scope::Wot
                    };
                    match sk.move_skill(name, to, now) {
                        Ok(()) => {
                            ToolResult::ok(format!("Skill '{name}' is now {}.", describe(to)))
                        }
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                other => ToolResult::err(format!(
                    "unknown action {other:?}; use list, load, save, patch, feedback or share"
                )),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::blocks::Blocks;
    use crate::memory::{MemoryCtx, MemoryStore};
    use crate::skills::Skills;
    use crate::tools::testutil::TempDir;
    use std::sync::Arc;

    fn ctx(d: &TempDir, bot: &str, store: Arc<MemoryStore>) -> ToolCtx {
        ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: Some(MemoryCtx {
                store,
                blocks: Blocks::new(d.path().join(bot).join("memory")),
                skills: Skills::new(d.path().join(bot).join("skills"))
                    .with_shared(d.path().join("shared-skills")),
                bot: bot.into(),
                session: "s1".into(),
                embedder: None,
                known_skills: None,
                read_only: false,
            }),
        }
    }

    async fn run(c: &ToolCtx, args: Value) -> ToolResult {
        SkillTool.call(c, args).await
    }

    #[tokio::test]
    async fn skills_are_saved_loaded_patched_and_rated_without_approval() {
        let d = TempDir::new();
        let c = ctx(&d, "ada", Arc::new(MemoryStore::open_in_memory().unwrap()));
        let r = run(
            &c,
            json!({"action":"save","name":"deploy","description":"Deploy with Docker",
            "body":"1. build\n2. push","reason":"worked out today"}),
        )
        .await;
        assert!(
            r.ok && r.output.contains("Created") && r.output.contains("private"),
            "{}",
            r.output
        );
        assert!(
            run(&c, json!({"action":"load","name":"deploy"}))
                .await
                .output
                .contains("1. build")
        );

        let p = run(
            &c,
            json!({"action":"patch","name":"deploy","find":"2. push","with":"2. test\n3. push"}),
        )
        .await;
        assert!(p.ok, "{}", p.output);
        let loaded = run(&c, json!({"action":"load","name":"deploy"}))
            .await
            .output;
        assert!(loaded.contains("2. test") && loaded.contains("3. push"));
        assert!(
            !run(
                &c,
                json!({"action":"patch","name":"deploy","find":"nope","with":"x"})
            )
            .await
            .ok
        );

        run(&c, json!({"action":"feedback","name":"deploy","worked":false,"note":"docker login was missing"})).await;
        let again = run(&c, json!({"action":"load","name":"deploy"}))
            .await
            .output;
        assert!(
            again.contains("failed 1 of 1") && again.contains("docker login"),
            "{again}"
        );
        let list = run(&c, json!({"action":"list"})).await.output;
        assert!(
            list.contains("used 3×") && list.contains("1 failed"),
            "{list}"
        );
    }

    #[tokio::test]
    async fn shared_skills_reach_every_wot_and_can_be_moved() {
        let d = TempDir::new();
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let (ada, bob) = (ctx(&d, "ada", store.clone()), ctx(&d, "bob", store));
        run(
            &ada,
            json!({"action":"save","name":"release","description":"Cut a release",
            "body":"tag, push","shared":true}),
        )
        .await;
        run(
            &ada,
            json!({"action":"save","name":"mine","description":"Ada's thing","body":"x"}),
        )
        .await;
        let list = run(&bob, json!({"action":"list"})).await.output;
        assert!(
            list.contains("release (shared)") && !list.contains("mine"),
            "{list}"
        );
        assert!(
            run(&bob, json!({"action":"load","name":"release"}))
                .await
                .ok
        );

        // Bob improves the shared skill; ada sees the new version.
        run(&bob, json!({"action":"patch","name":"release","find":"tag, push","with":"tag, push, announce"})).await;
        assert!(
            run(&ada, json!({"action":"load","name":"release"}))
                .await
                .output
                .contains("announce")
        );

        // Ada shares her private skill; bob then has it.
        assert!(run(&ada, json!({"action":"share","name":"mine"})).await.ok);
        assert!(run(&bob, json!({"action":"load","name":"mine"})).await.ok);
        assert!(
            run(&ada, json!({"action":"share","name":"mine","shared":false}))
                .await
                .ok
        );
        assert!(!run(&bob, json!({"action":"load","name":"mine"})).await.ok);
    }

    #[tokio::test]
    async fn pinned_skills_are_marked_and_the_spec_says_what_that_means() {
        let d = TempDir::new();
        let c = ctx(&d, "ada", Arc::new(MemoryStore::open_in_memory().unwrap()));
        run(
            &c,
            json!({"action":"save","name":"deploy","description":"Deploy with Docker","body":"1. build"}),
        )
        .await;
        c.memory
            .as_ref()
            .unwrap()
            .skills
            .set_pinned("deploy", true)
            .unwrap();
        let list = run(&c, json!({"action":"list"})).await.output;
        assert!(list.contains("deploy (pinned)"), "{list}");

        let spec = SkillTool.spec();
        assert!(
            spec.description.contains(
                "`list` marks pinned skills; a pinned skill cannot be saved or patched — tell the user what you would change instead"
            ),
            "{}",
            spec.description
        );
        assert!(
            spec.description.contains(
                "`share shared=false` on a shared skill makes it private to you alone (gone for everyone) — only when the user explicitly asked about that skill"
            ),
            "{}",
            spec.description
        );

        // The read-only (sub-agent) refusal names every action still allowed.
        let mut ro = ToolCtx {
            memory: Some(c.memory.as_ref().unwrap().clone()),
            ..ctx(&d, "ada", Arc::new(MemoryStore::open_in_memory().unwrap()))
        };
        ro.memory.as_mut().unwrap().read_only = true;
        let r = run(
            &ro,
            json!({"action":"save","name":"x","description":"d","body":"b"}),
        )
        .await;
        assert!(
            !r.ok && r.output.contains("(use `list`, `load` or `feedback`)"),
            "{}",
            r.output
        );
    }

    #[tokio::test]
    async fn bad_input_is_reported() {
        let d = TempDir::new();
        let c = ctx(&d, "ada", Arc::new(MemoryStore::open_in_memory().unwrap()));
        for args in [
            json!({"action":"save","name":"x"}),
            json!({"action":"save","name":"Bad Name","description":"d","body":"b"}),
            json!({"action":"save","name":"ok","description":"d","body":"key sk-abcdefghijklmnopqrstuv"}),
            json!({"action":"load"}),
            json!({"action":"feedback","name":"missing","worked":true}),
            json!({"action":"nope"}),
        ] {
            assert!(!run(&c, args).await.ok);
        }
    }
}
