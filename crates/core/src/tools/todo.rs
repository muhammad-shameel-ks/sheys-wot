//! The `todo` tool: the wot's own visible checklist for the work in progress.
//!
//! Like `react`, execution is intercepted in the agent loop (`agent.rs`), which owns the
//! journal: it appends `TodosUpdated` with the whole list, so the last event is the state.
//! This module owns the spec, the validation, and how the list is written for the model.

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use wot_protocol::{SessionEvent, TodoItem, TodoStatus};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

pub const MAX_TODOS: usize = 30;
const MAX_TEXT_CHARS: usize = 200;

pub struct TodoTool;

/// The full replacement list from the call's arguments. An empty list clears it.
pub fn parse(args: &Value) -> Result<Vec<TodoItem>, String> {
    let Some(list) = args.get("todos").and_then(Value::as_array) else {
        return Err("`todos` must be the full list (use [] to clear it)".into());
    };
    if list.len() > MAX_TODOS {
        return Err(format!("too many todos: keep it to {MAX_TODOS} or fewer"));
    }
    list.iter()
        .enumerate()
        .map(|(i, v)| {
            let n = i + 1;
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty() {
                return Err(format!("todo {n} has no `text`"));
            }
            if text.chars().count() > MAX_TEXT_CHARS {
                return Err(format!(
                    "todo {n} is too long: one short line (at most {MAX_TEXT_CHARS} characters)"
                ));
            }
            let status = match v.get("status").and_then(Value::as_str) {
                None | Some("pending") => TodoStatus::Pending,
                Some("in_progress") => TodoStatus::InProgress,
                Some("done") => TodoStatus::Done,
                Some(other) => {
                    return Err(format!(
                        "todo {n}: unknown status `{other}` (pending, in_progress or done)"
                    ));
                }
            };
            Ok(TodoItem { text, status })
        })
        .collect()
}

/// The tool result after an update.
pub fn summary(todos: &[TodoItem]) -> String {
    if todos.is_empty() {
        return "Todo list cleared".into();
    }
    let done = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Done)
        .count();
    format!("Todo list updated: {done}/{} done", todos.len())
}

const CARRIED: &str = "\n\n[Your todo list when this history was compacted]\n";

/// The unfinished list to carry over a compaction (its calls are about to leave the prompt).
/// `None` when there is no list or everything on it is done.
pub fn carried(events: &[(u64, SessionEvent)]) -> Option<String> {
    let active = crate::state::active_view(events);
    let todos = active.iter().rev().find_map(|(_, e)| match e {
        SessionEvent::TodosUpdated { todos } => Some(todos),
        _ => None,
    })?;
    if todos.iter().all(|t| t.status == TodoStatus::Done) {
        return None;
    }
    let lines: Vec<String> = todos
        .iter()
        .map(|t| {
            let mark = match t.status {
                TodoStatus::Pending => "[ ]",
                TodoStatus::InProgress => "[in progress]",
                TodoStatus::Done => "[done]",
            };
            format!("{mark} {}", t.text)
        })
        .collect();
    Some(format!("{CARRIED}{}", lines.join("\n")))
}

/// `summary` without a list an earlier compaction carried, so a stale one is never re-summarized.
pub fn without_carried(summary: &str) -> &str {
    summary.rfind(CARRIED).map_or(summary, |i| &summary[..i])
}

impl Tool for TodoTool {
    fn name(&self) -> &str {
        "todo"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "todo".into(),
            description:
                "Keep a short checklist of what you are doing; the user sees it live above \
                the message box. Use it for work with three or more steps, not for quick answers. \
                Every call replaces the whole list, so always send all items. Keep one item \
                in_progress at a time, mark items done as soon as they are, and send the update in \
                the same step as your other work. Send [] to drop a list that no longer applies."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "description": "The full list, in order",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string", "description": "One short line, e.g. Write the migration"},
                                "status": {"type": "string", "enum": ["pending", "in_progress", "done"]}
                            },
                            "required": ["text", "status"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        }
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn risk(&self, _: &Value, _: &std::path::Path) -> Risk {
        Risk::ReadOnly
    }

    fn call<'a>(&'a self, _ctx: &'a ToolCtx, _args: Value) -> BoxFuture<'a, ToolResult> {
        // Intercepted by the agent loop; reaching here means it was not.
        Box::pin(async move { ToolResult::err("todo is handled by the agent loop") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, status: TodoStatus) -> TodoItem {
        TodoItem {
            text: text.into(),
            status,
        }
    }

    #[test]
    fn parses_the_full_list_and_rejects_bad_items() {
        let ok = parse(&json!({"todos": [
            {"text": " read \n code ", "status": "done"},
            {"text": "write", "status": "in_progress"},
            {"text": "test"}
        ]}))
        .unwrap();
        assert_eq!(
            ok,
            [
                item("read code", TodoStatus::Done),
                item("write", TodoStatus::InProgress),
                item("test", TodoStatus::Pending)
            ]
        );
        assert!(parse(&json!({"todos": []})).unwrap().is_empty());
        for bad in [
            json!({}),
            json!({"todos": "x"}),
            json!({"todos": [{"text": " "}]}),
            json!({"todos": [{"text": "a", "status": "later"}]}),
            json!({"todos": [{"text": "a".repeat(201)}]}),
            json!({"todos": vec![json!({"text": "a"}); MAX_TODOS + 1]}),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn carries_only_an_unfinished_list_and_strips_it_again() {
        let ev = |todos| (1, SessionEvent::TodosUpdated { todos });
        assert_eq!(carried(&[]), None);
        assert_eq!(carried(&[ev(vec![item("a", TodoStatus::Done)])]), None);
        let text = carried(&[ev(vec![
            item("a", TodoStatus::Done),
            item("b", TodoStatus::InProgress),
        ])])
        .unwrap();
        assert!(text.contains("[done] a\n[in progress] b"), "{text}");
        assert_eq!(without_carried(&format!("sum{text}")), "sum");
        assert_eq!(without_carried("sum"), "sum");
    }
}
