//! OpenCode's event stream turned into [`AgentEvent`]s. No I/O: [`State::apply`] takes one event and
//! says what to do.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use wot_protocol::{
    ApprovalMode, Spend, TodoItem, TodoStatus, WorkOption, WorkPrompt, WorkQuestion,
};

use crate::llm::opencode_cli::usage_of;
use crate::tools::{MAX_OUTPUT_BYTES, safe_bash};
use crate::work::AgentEvent;

#[derive(Debug, PartialEq)]
pub(super) enum Act {
    Emit(AgentEvent),
    /// Allow a permission request ourselves (`ok`), or refuse it.
    Reply {
        session: String,
        request: String,
        ok: bool,
    },
    /// Stop a session that runs without a turn of ours.
    Interrupt(String),
}

pub(super) enum Pending {
    Permission {
        session: String,
        action: String,
        /// The patterns OpenCode would remember for "always".
        save: Vec<String>,
    },
    Question {
        session: String,
        /// OpenCode's form fields, in the order of the prompts.
        fields: Vec<Value>,
    },
}

struct Child {
    parent: String,
    title: String,
    running: bool,
}

#[derive(Default)]
struct Tool {
    name: String,
    args: Value,
    /// `ToolStarted` was sent and `ToolFinished` is owed.
    open: bool,
}

pub(super) struct State {
    pub root: String,
    cwd: PathBuf,
    pub mode: ApprovalMode,
    /// `Some(armed)` while a turn runs; armed once OpenCode took our message, so that late events
    /// of the turn before cannot end this one.
    turn: Option<bool>,
    /// Which turn this is, so that a late "stop that turn" of ours cannot end the next.
    pub turns: u64,
    /// Messages posted that have not shown up in the inbox yet.
    pub posting: u32,
    /// Root inbox items not delivered yet.
    inbox: HashSet<String>,
    root_running: bool,
    children: HashMap<String, Child>,
    /// Direct sub-agents that ended and whose result has not reached the inbox yet.
    owed: HashSet<String>,
    tools: HashMap<(String, String), Tool>,
    pub pending: HashMap<String, Pending>,
    /// "Allow for the session", kept here so that OpenCode saves no rule.
    pub allowed: Vec<(String, String)>,
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn strings(v: &Value) -> Vec<String> {
    let list = v.as_array().into_iter().flatten();
    list.filter_map(|s| s.as_str().map(str::to_owned)).collect()
}

impl State {
    pub fn new(root: String, cwd: PathBuf, mode: ApprovalMode) -> Self {
        Self {
            root,
            cwd,
            mode,
            turn: None,
            turns: 0,
            posting: 0,
            inbox: HashSet::new(),
            root_running: false,
            children: HashMap::new(),
            owed: HashSet::new(),
            tools: HashMap::new(),
            pending: HashMap::new(),
            allowed: Vec::new(),
        }
    }

    pub fn in_turn(&self) -> bool {
        self.turn.is_some()
    }

    /// Start a turn; false when one already runs.
    pub fn begin(&mut self) -> bool {
        if self.turn.is_some() {
            return false;
        }
        self.turn = Some(false);
        self.turns += 1;
        true
    }

    /// The message that was to start the turn was refused.
    pub fn abandon(&mut self) {
        self.turn = None;
    }

    pub fn running_sessions(&self) -> Vec<String> {
        let mut out = vec![self.root.clone()];
        let children = self.children.iter().filter(|(_, c)| c.running);
        out.extend(children.map(|(id, _)| id.clone()));
        out
    }

    /// `event`, attributed to the sub-agent it happened in.
    fn emit(&self, session: &str, event: AgentEvent) -> Act {
        match self.children.get(session) {
            Some(c) => Act::Emit(AgentEvent::Child {
                child: session.to_owned(),
                parent: (c.parent != self.root).then(|| c.parent.clone()),
                title: c.title.clone(),
                event: Box::new(event),
            }),
            None => Act::Emit(event),
        }
    }

    fn live(&self, session: &str) -> bool {
        if session == self.root {
            self.turn == Some(true)
        } else {
            self.children.get(session).is_some_and(|c| c.running)
        }
    }

    fn close_tools(&mut self, session: &str, out: &mut Vec<Act>) {
        let mut open: Vec<String> = Vec::new();
        self.tools.retain(|(s, call), t| {
            if s == session && t.open {
                open.push(call.clone());
            }
            s != session
        });
        open.sort();
        for call in open {
            let event = AgentEvent::ToolFinished {
                call,
                ok: false,
                output: "Stopped before it finished.".to_owned(),
                diff: String::new(),
            };
            out.push(self.emit(session, event));
        }
    }

    fn end_child(&mut self, session: &str, event: AgentEvent, out: &mut Vec<Act>) {
        if !self.live(session) {
            return;
        }
        self.close_tools(session, out);
        out.push(self.emit(session, event));
        if let Some(c) = self.children.get_mut(session) {
            c.running = false;
            if c.parent == self.root {
                self.owed.insert(session.to_owned());
            }
        }
    }

    /// End everything that runs: the turn with `last`, its sub-agents as interrupted.
    fn end(&mut self, last: AgentEvent, out: &mut Vec<Act>) {
        let children = self.running_sessions().split_off(1);
        for child in children {
            self.end_child(&child, AgentEvent::TurnInterrupted, out);
            out.push(Act::Interrupt(child));
        }
        let mut pending: Vec<String> = self.pending.drain().map(|(id, _)| id).collect();
        pending.sort();
        out.extend(
            pending
                .into_iter()
                .map(|id| Act::Emit(AgentEvent::Withdrawn { id })),
        );
        let root = self.root.clone();
        self.close_tools(&root, out);
        self.turn = None;
        self.posting = 0;
        self.inbox.clear();
        self.owed.clear();
        out.push(Act::Emit(last));
    }

    /// The turn is over once nothing runs and OpenCode has nothing left to feed the agent: a
    /// steered message or a sub-agent's result starts the agent again by itself.
    fn maybe_complete(&mut self, out: &mut Vec<Act>) {
        let waiting = self.root_running
            || self.posting > 0
            || !self.inbox.is_empty()
            || !self.owed.is_empty()
            || self.children.values().any(|c| c.running);
        if self.turn == Some(true) && !waiting {
            self.end(AgentEvent::TurnCompleted, out);
        }
    }

    pub fn apply(&mut self, event: &Value) -> Vec<Act> {
        let mut out = Vec::new();
        let data = &event["data"];
        let kind = str_of(event, "type");
        let session = match str_of(data, "sessionID") {
            "" => str_of(&data["form"], "sessionID"),
            s => s,
        }
        .to_owned();
        let is_root = session == self.root;
        match kind {
            // From ourselves.
            "wot.interrupt" if self.turn.is_some() && event["turn"] == self.turns => {
                self.end(AgentEvent::TurnInterrupted, &mut out)
            }
            "wot.recheck" => self.maybe_complete(&mut out),
            "wot.exited" => {
                let why = AgentEvent::Exited("the OpenCode server stopped".to_owned());
                self.end(why, &mut out);
                out.retain(|a| matches!(a, Act::Emit(_)));
            }

            "session.created" => {
                let parent = str_of(data, "parentID").to_owned();
                if !parent.is_empty() && !is_root {
                    let title = str_of(data, "title").to_owned();
                    // Only one that a running turn started counts.
                    let running = self.turn.is_some();
                    self.children.insert(
                        session,
                        Child {
                            parent,
                            title,
                            running,
                        },
                    );
                }
            }
            "session.inbox.enqueued" if is_root => {
                self.inbox.insert(str_of(data, "inboxID").to_owned());
                let item = &data["item"];
                if str_of(item, "type") == "user" {
                    self.posting = self.posting.saturating_sub(1);
                    self.turn = self.turn.map(|_| true);
                } else if let Some(child) = item
                    .pointer("/payload/metadata/childID")
                    .and_then(Value::as_str)
                {
                    self.owed.remove(child);
                }
            }
            "session.inbox.delivered" | "session.inbox.cancelled" if is_root => {
                self.inbox.remove(str_of(data, "inboxID"));
            }
            "session.execution.started" => {
                if is_root {
                    self.root_running = true;
                } else if let Some(c) = self.children.get_mut(&session) {
                    c.running = self.turn.is_some();
                }
                // Nothing of ours runs now, so this one would run unseen.
                if self.turn.is_none() {
                    out.push(Act::Interrupt(session));
                }
            }
            "session.execution.succeeded" => {
                if is_root {
                    self.root_running = false;
                } else {
                    self.end_child(&session, AgentEvent::TurnCompleted, &mut out);
                }
                self.maybe_complete(&mut out);
            }
            "session.execution.failed" | "session.execution.interrupted" => {
                let failed = kind == "session.execution.failed";
                let last = if failed {
                    let why: String = str_of(&data["error"], "message")
                        .chars()
                        .take(2000)
                        .collect();
                    AgentEvent::TurnFailed(why)
                } else {
                    AgentEvent::TurnInterrupted
                };
                if is_root {
                    self.root_running = false;
                    if self.turn == Some(true) {
                        self.end(last, &mut out);
                    }
                } else {
                    self.end_child(&session, last, &mut out);
                    self.maybe_complete(&mut out);
                }
            }
            "session.text.delta" if self.live(&session) => {
                let text = str_of(data, "delta").to_owned();
                out.push(self.emit(&session, AgentEvent::Text(text)));
            }
            "session.text.ended" if self.live(&session) => {
                out.push(self.emit(&session, AgentEvent::TextDone));
            }
            "session.tool.input.started" => {
                let tool = Tool {
                    name: str_of(data, "name").to_owned(),
                    ..Tool::default()
                };
                let key = (session, str_of(data, "id").to_owned());
                self.tools.insert(key, tool);
            }
            "session.tool.called" if self.live(&session) => {
                let call = str_of(data, "id").to_owned();
                let tool = self
                    .tools
                    .entry((session.clone(), call.clone()))
                    .or_default();
                let (name, args) = map_tool(&tool.name, &data["input"]);
                tool.args = args.clone();
                tool.open = true;
                let todos = (tool.name == "todowrite").then(|| todos(&data["input"]));
                if let Some(todos) = todos.filter(|_| is_root) {
                    out.push(Act::Emit(AgentEvent::Todos(todos)));
                }
                let started = AgentEvent::ToolStarted {
                    call,
                    tool: name,
                    args,
                };
                out.push(self.emit(&session, started));
            }
            "session.tool.success" | "session.tool.failed" => {
                let call = str_of(data, "id").to_owned();
                let meta = &data["metadata"];
                let tool = self.tools.remove(&(session.clone(), call.clone()));
                if let Some(tool) = tool.filter(|t| t.open) {
                    // A sub-agent the tool waited for sends no separate result.
                    if tool.name == "subagent" && str_of(meta, "status") != "running" {
                        self.owed.remove(str_of(meta, "sessionID"));
                    }
                    let failed = kind == "session.tool.failed";
                    let exit = meta.get("exit").and_then(Value::as_i64).unwrap_or(0);
                    let mut output = text_of(&data["content"]);
                    if failed && output.is_empty() {
                        output = str_of(&data["error"], "message").to_owned();
                    }
                    let finished = AgentEvent::ToolFinished {
                        call,
                        ok: !failed && exit == 0,
                        output: capped(output),
                        diff: diff_of(meta),
                    };
                    out.push(self.emit(&session, finished));
                }
            }
            "session.step.ended" | "session.step.failed" if self.turn.is_some() => {
                if let Some(u) = usage_of(&data["tokens"]) {
                    let cost = data["cost"].as_f64().unwrap_or(0.0);
                    let spend = Spend {
                        input_tokens: u.input_tokens,
                        output_tokens: u.output_tokens,
                        cached_tokens: u.cached_tokens,
                        cost_micro_usd: (cost * 1e6).round() as u64,
                    };
                    out.push(self.emit(&session, AgentEvent::Usage(spend)));
                }
            }
            "permission.asked" => self.permission(session, data, &mut out),
            "permission.replied" => {
                let id = str_of(data, "requestID");
                if self.pending.remove(id).is_some() {
                    out.push(Act::Emit(AgentEvent::Withdrawn { id: id.to_owned() }));
                }
            }
            "form.created" => {
                let form = &data["form"];
                let id = str_of(form, "id").to_owned();
                let fields = form["fields"].as_array().cloned().unwrap_or_default();
                if self.turn.is_some() {
                    let question = WorkQuestion {
                        id: id.clone(),
                        prompts: fields.iter().map(prompt_of).collect(),
                    };
                    self.pending
                        .insert(id, Pending::Question { session, fields });
                    out.push(Act::Emit(AgentEvent::Question(question)));
                }
            }
            "form.replied" | "form.cancelled" => {
                let id = str_of(data, "id");
                if self.pending.remove(id).is_some() {
                    out.push(Act::Emit(AgentEvent::Withdrawn { id: id.to_owned() }));
                }
            }
            _ => {}
        }
        out
    }

    fn permission(&mut self, session: String, data: &Value, out: &mut Vec<Act>) {
        let request = str_of(data, "id").to_owned();
        if self.turn.is_none() {
            out.push(Act::Reply {
                session,
                request,
                ok: false,
            });
            return;
        }
        let action = str_of(data, "action").to_owned();
        let resources = strings(&data["resources"]);
        let call = data.pointer("/source/id").and_then(Value::as_str);
        let args = call
            .and_then(|c| self.tools.get(&(session.clone(), c.to_owned())))
            .map(|t| &t.args);
        if self.mode == ApprovalMode::Yolo
            || self.remembered(&action, &resources)
            || (action == "shell" && args.is_some_and(|a| self.read_only(a)))
        {
            out.push(Act::Reply {
                session,
                request,
                ok: true,
            });
            return;
        }
        let diff = diff_of(&data["metadata"]);
        let command = args.map(|a| str_of(a, "command")).unwrap_or("");
        let what = resources.join("\n");
        let summary = match action.as_str() {
            "shell" if !command.is_empty() => command.to_owned(),
            "edit" if !diff.is_empty() => format!("{what}\n{diff}"),
            "external_directory" => format!("Outside the workspace: {what}\n{command}"),
            _ => match args.filter(|a| !a.is_null() && what == "*") {
                Some(a) => a.to_string(),
                None => what,
            },
        };
        let save = strings(&data["save"]);
        let asked = AgentEvent::Permission {
            id: request.clone(),
            call: call.map(str::to_owned),
            tool: map_name(&action).to_owned(),
            summary: capped(summary.trim_end().to_owned()),
            session_approvable: !save.is_empty(),
        };
        self.pending.insert(
            request,
            Pending::Permission {
                session,
                action,
                save,
            },
        );
        out.push(Act::Emit(asked));
    }

    /// Every resource is covered by something allowed for the session.
    fn remembered(&self, action: &str, resources: &[String]) -> bool {
        let covers = |pattern: &str, resource: &str| match pattern.strip_suffix('*') {
            Some("") => true,
            Some(start) => resource.starts_with(start) || resource == start.trim_end(),
            None => resource == pattern,
        };
        !resources.is_empty()
            && resources.iter().all(|r| {
                let mut allowed = self.allowed.iter();
                allowed.any(|(a, p)| a == action && covers(p, r))
            })
    }

    /// A command wot's own `bash` would run without asking.
    fn read_only(&self, args: &Value) -> bool {
        let dir = match str_of(args, "workdir") {
            "" => self.cwd.clone(),
            d => self.cwd.join(d),
        };
        let inside =
            dir.starts_with(&self.cwd) && !dir.components().any(|c| c == Component::ParentDir);
        inside && safe_bash::is_read_only(str_of(args, "command"), Path::new(&dir))
    }
}

/// wot's name for an OpenCode tool or permission action.
fn map_name(name: &str) -> &str {
    match name {
        "shell" => "bash",
        "webfetch" => "fetch",
        "subagent" => "task",
        other => other,
    }
}

/// The tool under wot's name, with wot's argument names.
fn map_tool(name: &str, input: &Value) -> (String, Value) {
    let mut args = input.clone();
    if let Some(map) = args.as_object_mut() {
        for (from, to) in [
            ("filePath", "path"),
            ("oldString", "old_string"),
            ("newString", "new_string"),
        ] {
            if let Some(v) = map.remove(from) {
                map.insert(to.to_owned(), v);
            }
        }
    }
    (map_name(name).to_owned(), args)
}

fn todos(input: &Value) -> Vec<TodoItem> {
    let list = input["todos"].as_array().into_iter().flatten();
    list.filter(|t| str_of(t, "status") != "cancelled")
        .map(|t| TodoItem {
            text: str_of(t, "content").to_owned(),
            status: match str_of(t, "status") {
                "in_progress" => TodoStatus::InProgress,
                "completed" => TodoStatus::Done,
                _ => TodoStatus::Pending,
            },
        })
        .collect()
}

fn text_of(content: &Value) -> String {
    let parts = content.as_array().into_iter().flatten();
    let texts: Vec<&str> = parts.filter_map(|p| p["text"].as_str()).collect();
    texts.join("\n")
}

fn capped(mut text: String) -> String {
    if text.len() > MAX_OUTPUT_BYTES {
        let mut end = MAX_OUTPUT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// The hunks of every changed file in a tool's (or permission's) metadata.
fn diff_of(metadata: &Value) -> String {
    let mut out = String::new();
    for file in metadata["files"].as_array().into_iter().flatten() {
        let patch = str_of(file, "patch");
        if let Some(at) = patch.find("\n@@") {
            out.push_str(&patch[at + 1..]);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    capped(out)
}

fn prompt_of(field: &Value) -> WorkPrompt {
    let option = |label: &str, description: &str| WorkOption {
        label: label.to_owned(),
        description: description.to_owned(),
    };
    let options = match str_of(field, "type") {
        "boolean" => vec![option("Yes", ""), option("No", "")],
        _ => field["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| option(str_of(o, "label"), str_of(o, "description")))
            .collect(),
    };
    let (title, description) = (str_of(field, "title"), str_of(field, "description"));
    let question = match (description, str_of(field, "url")) {
        ("", "") => title.to_owned(),
        (d, "") => d.to_owned(),
        (d, url) => format!("{d} {url}").trim().to_owned(),
    };
    WorkPrompt {
        header: title.to_owned(),
        question,
        options,
        multiple: str_of(field, "type") == "multiselect",
    }
}

/// The form answer for what the user picked; `None` declines in words, so the agent goes on.
pub(super) fn answer_of(fields: &[Value], answers: Option<&[Vec<String>]>) -> Value {
    let mut out = serde_json::Map::new();
    for (i, field) in fields.iter().enumerate() {
        let declined = vec!["The user declined to answer.".to_owned()];
        let picked = match answers {
            Some(a) => a.get(i).map(Vec::as_slice).unwrap_or_default(),
            None => &declined,
        };
        // Labels are what the user saw; the form wants values.
        let value = |label: &String| {
            let options = field["options"].as_array().into_iter().flatten();
            let mut hit = options.filter(|o| str_of(o, "label") == label);
            hit.next()
                .map_or_else(|| label.clone(), |o| str_of(o, "value").to_owned())
        };
        let first = picked.first().map(value);
        let answer = match str_of(field, "type") {
            "multiselect" => json!(picked.iter().map(value).collect::<Vec<_>>()),
            "boolean" => json!(first.is_some_and(|v| v == "Yes")),
            "number" | "integer" => match first.as_deref().map(str::parse::<f64>) {
                Some(Ok(n)) if n.fract() == 0.0 => json!(n as i64),
                Some(Ok(n)) => json!(n),
                _ => continue,
            },
            _ => match first {
                Some(v) => json!(v),
                None => continue,
            },
        };
        out.insert(str_of(field, "key").to_owned(), answer);
    }
    Value::Object(out)
}
