//! What the CLI prints, as [`AgentEvent`]s, and the frames that answer it. No I/O.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wot_protocol::{
    ApprovalDecision, Spend, TodoItem, TodoStatus, WorkOption, WorkPrompt, WorkQuestion,
};

use super::{AgentEvent, Delivery, WorkError, failed};
use crate::tools::hashline::text_diff;
use crate::tools::{MAX_OUTPUT_BYTES, bound};

const DIFF_MAX_BYTES: usize = 32 * 1024;

#[derive(Default)]
pub(super) struct Out {
    pub events: Vec<AgentEvent>,
    /// To be written to the CLI's stdin.
    pub frames: Vec<Value>,
}

/// An unfinished tool call.
struct Call {
    /// The CLI's name.
    name: String,
    input: Value,
    /// The sub-agent that made it.
    child: Option<String>,
}

/// One of the CLI's sub-agents, keyed by the id of the call that started it.
struct Agent {
    parent: Option<String>,
    title: String,
    task: Option<String>,
    background: bool,
    /// Something of it was shown, so its end is too.
    seen: bool,
    ended: bool,
}

struct Request {
    call: Option<String>,
    tool: String,
    input: Value,
    /// Permission updates that "allow for this session" applies.
    session: Vec<Value>,
}

#[derive(Clone, Copy)]
enum End {
    Completed,
    Interrupted,
    Failed,
}

#[derive(Default)]
pub(super) struct Mapper {
    cwd: PathBuf,
    /// The permission mode we want the CLI in.
    mode: String,
    native: Option<String>,
    /// A message of ours is being worked on.
    turn: bool,
    /// The CLI is in a turn of its own (it starts one by itself when a sub-agent reports back).
    busy: bool,
    /// The result of our own message has arrived.
    answered: bool,
    interrupting: bool,
    /// Steering messages the CLI has not picked up yet.
    steers: HashSet<String>,
    calls: HashMap<String, Call>,
    agents: HashMap<String, Agent>,
    requests: HashMap<String, Request>,
    /// Id of the message being streamed, so its full copy is not shown twice.
    streamed: Option<String>,
    /// A text block is being streamed.
    writing: bool,
    todos: Vec<(String, TodoItem)>,
    /// What was reported already; `None` until known for a resumed conversation.
    used: Option<Spend>,
}

impl Mapper {
    /// `usage`: the CLI's per-model totals so far (`{}` for a new conversation), if known.
    pub fn new(cwd: PathBuf, mode: &str, usage: Option<Value>) -> Self {
        Self {
            cwd,
            mode: mode.to_owned(),
            used: usage.map(|u| totals(&u)),
            ..Self::default()
        }
    }

    pub fn set_mode(&mut self, mode: &str) {
        mode.clone_into(&mut self.mode);
    }

    pub fn send(
        &mut self,
        content: Vec<Value>,
        delivery: Delivery,
        out: &mut Out,
    ) -> Result<(), WorkError> {
        let mut frame = json!({"type": "user", "message": {"role": "user", "content": content}});
        match delivery {
            Delivery::Turn if self.turn => return Err(failed("a turn is already running")),
            Delivery::Turn => {
                self.turn = true;
                self.busy = true;
                self.answered = false;
                self.interrupting = false;
            }
            Delivery::Steer if !self.turn => return Err(failed("no turn is running")),
            Delivery::Steer => {
                let id = uuid()?;
                // `next`: read at the next step of the running turn.
                frame["priority"] = json!("next");
                frame["uuid"] = json!(id);
                self.steers.insert(id);
            }
        }
        out.frames.push(frame);
        Ok(())
    }

    pub fn interrupt(&mut self, out: &mut Out) {
        if !self.turn {
            return;
        }
        self.interrupting = true;
        self.steers.clear();
        out.frames.push(json!({
            "type": "control_request",
            "request_id": "interrupt",
            "request": {"subtype": "interrupt", "cancel_queued": true},
        }));
        for agent in self.agents.values().filter(|a| a.background && !a.ended) {
            if let Some(task) = &agent.task {
                out.frames.push(json!({
                    "type": "control_request",
                    "request_id": "stop",
                    "request": {"subtype": "stop_task", "task_id": task},
                }));
            }
        }
        // Only waiting on sub-agents: no `result` is coming.
        if !self.busy {
            self.end(End::Interrupted, None, out);
        }
    }

    pub fn permission(
        &mut self,
        id: &str,
        decision: ApprovalDecision,
        out: &mut Out,
    ) -> Result<(), WorkError> {
        let request = self.take(id, false)?;
        let mut body = if decision == ApprovalDecision::Deny {
            let message = if request.tool == "ExitPlanMode" {
                "The user did not approve the plan. Stop and wait for what they say."
            } else {
                "The user declined this."
            };
            json!({"behavior": "deny", "message": message, "decisionClassification": "user_reject"})
        } else {
            let mut body = json!({"behavior": "allow", "updatedInput": request.input, "decisionClassification": "user_temporary"});
            if decision == ApprovalDecision::ApproveForSession && !request.session.is_empty() {
                // A mode the user agreed to is the mode we want from now on.
                for mode in request.session.iter().filter_map(|u| u["mode"].as_str()) {
                    mode.clone_into(&mut self.mode);
                }
                body["updatedPermissions"] = Value::Array(request.session);
                body["decisionClassification"] = json!("user_permanent");
            }
            body
        };
        body["toolUseID"] = json!(request.call);
        out.frames.push(respond(id, body));
        Ok(())
    }

    pub fn question(
        &mut self,
        id: &str,
        answers: Option<Vec<Vec<String>>>,
        out: &mut Out,
    ) -> Result<(), WorkError> {
        let request = self.take(id, true)?;
        let mut body = match answers {
            None => json!({"behavior": "deny", "message": "The user declined to answer."}),
            Some(answers) => {
                let mut input = request.input;
                let chosen: serde_json::Map<String, Value> = list(&input["questions"])
                    .iter()
                    .zip(answers)
                    .map(|(q, a)| (text(&q["question"]).to_owned(), json!(a.join(", "))))
                    .collect();
                input["answers"] = Value::Object(chosen);
                json!({"behavior": "allow", "updatedInput": input})
            }
        };
        body["toolUseID"] = json!(request.call);
        out.frames.push(respond(id, body));
        Ok(())
    }

    fn take(&mut self, id: &str, question: bool) -> Result<Request, WorkError> {
        match self.requests.get(id) {
            Some(r) if (r.tool == "AskUserQuestion") == question => {}
            _ => return Err(failed("that request is no longer open")),
        }
        self.requests
            .remove(id)
            .ok_or_else(|| failed("that request is no longer open"))
    }

    /// The process ended by itself.
    pub fn exited(&mut self, reason: String, out: &mut Out) {
        self.close_open(End::Failed, out);
        self.turn = false;
        out.events.push(AgentEvent::Exited(reason));
    }

    pub fn line(&mut self, event: &Value, out: &mut Out) {
        let child = event["parent_tool_use_id"].as_str();
        match text(&event["type"]) {
            "system" => self.system(event, out),
            "stream_event" if self.turn && child.is_none() => {
                self.busy = true;
                self.stream(&event["event"], out);
            }
            "assistant" if self.turn => self.assistant(event, child, out),
            "user" if self.turn => self.results(event, child, out),
            "result" => self.result(event, out),
            "control_request" => self.request(event, out),
            "control_cancel_request" => {
                let id = text(&event["request_id"]);
                if self.requests.remove(id).is_some() {
                    out.events.push(AgentEvent::Withdrawn { id: id.to_owned() });
                }
            }
            "command_lifecycle" if event["state"] != "queued" => {
                self.steers.remove(text(&event["command_uuid"]));
            }
            _ => {}
        }
    }

    fn system(&mut self, event: &Value, out: &mut Out) {
        match text(&event["subtype"]) {
            "init" => {
                let id = text(&event["session_id"]);
                if !id.is_empty() && self.native.as_deref() != Some(id) {
                    self.native = Some(id.to_owned());
                    out.events.push(AgentEvent::NativeId(id.to_owned()));
                }
            }
            // Leaving plan mode drops to the CLI's default: put ours back.
            "status" => {
                let mode = text(&event["permissionMode"]);
                if !mode.is_empty() && mode != "plan" && mode != self.mode {
                    out.frames.push(json!({
                        "type": "control_request",
                        "request_id": "mode",
                        "request": {"subtype": "set_permission_mode", "mode": self.mode},
                    }));
                }
            }
            "task_started" if event["task_type"] == "local_agent" => {
                if let Some(agent) = self.agents.get_mut(text(&event["tool_use_id"])) {
                    agent.task = event["task_id"].as_str().map(str::to_owned);
                    agent.background = event["is_backgrounded"] == true;
                }
            }
            "task_updated" | "task_notification" => {
                let task = event["task_id"].as_str();
                let Some((id, agent)) = self
                    .agents
                    .iter_mut()
                    .find(|(_, a)| a.task.is_some() && a.task.as_deref() == task)
                else {
                    return;
                };
                if event["patch"]["is_backgrounded"] == true {
                    agent.background = true;
                }
                let status = event["status"]
                    .as_str()
                    .or_else(|| event["patch"]["status"].as_str());
                let end = match status {
                    Some("completed") => End::Completed,
                    Some("failed") => End::Failed,
                    Some("stopped" | "killed") => End::Interrupted,
                    _ => return,
                };
                let id = id.clone();
                self.end_agent(&id, end, out);
            }
            _ => {}
        }
    }

    /// Partial messages of the agent itself; sub-agents only send whole ones.
    fn stream(&mut self, event: &Value, out: &mut Out) {
        match text(&event["type"]) {
            "message_start" => {
                self.streamed = event["message"]["id"].as_str().map(str::to_owned);
            }
            "content_block_start" => self.writing = event["content_block"]["type"] == "text",
            "content_block_delta" if event["delta"]["type"] == "text_delta" => {
                let delta = text(&event["delta"]["text"]);
                if !delta.is_empty() {
                    out.events.push(AgentEvent::Text(delta.to_owned()));
                }
            }
            "content_block_stop" if std::mem::take(&mut self.writing) => {
                out.events.push(AgentEvent::TextDone);
            }
            _ => {}
        }
    }

    fn assistant(&mut self, event: &Value, child: Option<&str>, out: &mut Out) {
        let message = &event["message"];
        if child.is_none() {
            self.busy = true;
        }
        // An API failure is repeated by the `result`, which ends the turn with it.
        if !event["error"].is_null() {
            return;
        }
        let shown = child.is_none()
            && self.streamed.is_some()
            && message["id"].as_str() == self.streamed.as_deref();
        for block in list(&message["content"]) {
            match text(&block["type"]) {
                "text" if !shown && !text(&block["text"]).is_empty() => {
                    let piece = text(&block["text"]).to_owned();
                    self.emit(child, event, AgentEvent::Text(piece), out);
                    self.emit(child, event, AgentEvent::TextDone, out);
                }
                "tool_use" => self.tool_use(block, child, event, out),
                _ => {}
            }
        }
    }

    fn tool_use(&mut self, block: &Value, child: Option<&str>, event: &Value, out: &mut Out) {
        let (id, name, input) = (text(&block["id"]), text(&block["name"]), &block["input"]);
        self.calls.insert(
            id.to_owned(),
            Call {
                name: name.to_owned(),
                input: input.clone(),
                child: child.map(str::to_owned),
            },
        );
        if hidden(name) {
            return;
        }
        if matches!(name, "Agent" | "Task") {
            self.agents.insert(
                id.to_owned(),
                Agent {
                    parent: child.map(str::to_owned),
                    title: text(&input["description"]).to_owned(),
                    task: None,
                    background: false,
                    seen: false,
                    ended: false,
                },
            );
        }
        let (tool, args) = self.tool(name, input);
        let started = AgentEvent::ToolStarted {
            call: id.to_owned(),
            tool,
            args,
        };
        self.emit(child, event, started, out);
    }

    fn results(&mut self, event: &Value, child: Option<&str>, out: &mut Out) {
        for block in list(&event["message"]["content"]) {
            if block["type"] != "tool_result" {
                continue;
            }
            let id = text(&block["tool_use_id"]);
            let Some(call) = self.calls.remove(id) else {
                continue;
            };
            let ok = block["is_error"] != true;
            let details = &event["tool_use_result"];
            if hidden(&call.name) {
                if ok && child.is_none() {
                    self.todo(&call, details, out);
                }
                continue;
            }
            // A foreground sub-agent that sent no task events ends with its call.
            if self.agents.get(id).is_some_and(|a| !a.background) {
                let end = if ok { End::Completed } else { End::Failed };
                self.end_agent(id, end, out);
            }
            let finished = AgentEvent::ToolFinished {
                call: id.to_owned(),
                ok,
                output: bound(&output_text(&block["content"]), MAX_OUTPUT_BYTES),
                diff: if ok {
                    diff(&call, details)
                } else {
                    String::new()
                },
            };
            self.emit(child, event, finished, out);
        }
    }

    fn todo(&mut self, call: &Call, details: &Value, out: &mut Out) {
        let item = |text: &str, status: &str| TodoItem {
            text: text.to_owned(),
            status: match status {
                "in_progress" => TodoStatus::InProgress,
                "completed" => TodoStatus::Done,
                _ => TodoStatus::Pending,
            },
        };
        let input = &call.input;
        match call.name.as_str() {
            "TodoWrite" => {
                self.todos = list(&input["todos"])
                    .iter()
                    .map(|t| (String::new(), item(text(&t["content"]), text(&t["status"]))))
                    .collect();
            }
            "TaskCreate" => {
                let id = text(&details["task"]["id"]).to_owned();
                self.todos
                    .push((id, item(text(&input["subject"]), "pending")));
            }
            "TaskUpdate" => {
                let id = text(&input["taskId"]);
                let Some(at) = self.todos.iter().position(|(i, _)| i == id) else {
                    return;
                };
                if input["status"] == "deleted" {
                    self.todos.remove(at);
                } else {
                    let todo = &mut self.todos[at].1;
                    if let Some(subject) = input["subject"].as_str() {
                        subject.clone_into(&mut todo.text);
                    }
                    if let Some(status) = input["status"].as_str() {
                        todo.status = item("", status).status;
                    }
                }
            }
            _ => return,
        }
        let list = self.todos.iter().map(|(_, t)| t.clone()).collect();
        out.events.push(AgentEvent::Todos(list));
    }

    /// Send `event` as the agent's own, or as the sub-agent `child`'s.
    fn emit(&mut self, child: Option<&str>, from: &Value, event: AgentEvent, out: &mut Out) {
        let Some(child) = child else {
            out.events.push(event);
            return;
        };
        let agent = self
            .agents
            .entry(child.to_owned())
            .or_insert_with(|| Agent {
                parent: None,
                title: text(&from["task_description"]).to_owned(),
                task: None,
                background: false,
                seen: false,
                ended: false,
            });
        if !agent.ended {
            agent.seen = true;
            out.events.push(wrap(child, agent, event));
        }
    }

    fn end_agent(&mut self, id: &str, end: End, out: &mut Out) {
        let open: Vec<String> = self
            .calls
            .iter()
            .filter(|(_, c)| c.child.as_deref() == Some(id))
            .map(|(call, _)| call.clone())
            .collect();
        let Some(agent) = self.agents.get_mut(id) else {
            return;
        };
        if std::mem::replace(&mut agent.ended, true) || !agent.seen {
            return;
        }
        for call in open {
            if self.calls.remove(&call).is_some_and(|c| !hidden(&c.name)) {
                out.events.push(wrap(id, agent, unfinished(call)));
            }
        }
        let last = match end {
            End::Completed => AgentEvent::TurnCompleted,
            End::Interrupted => AgentEvent::TurnInterrupted,
            End::Failed => AgentEvent::TurnFailed("the sub-agent failed".into()),
        };
        out.events.push(wrap(id, agent, last));
    }

    /// End every sub-agent, tool call and request still open.
    fn close_open(&mut self, end: End, out: &mut Out) {
        let mut agents: Vec<String> = self.agents.keys().cloned().collect();
        agents.sort();
        for id in agents {
            self.end_agent(&id, end, out);
        }
        let mut calls: Vec<String> = self.calls.keys().cloned().collect();
        calls.sort();
        for call in calls {
            if self
                .calls
                .remove(&call)
                .is_some_and(|c| !hidden(&c.name) && c.child.is_none())
            {
                out.events.push(unfinished(call));
            }
        }
        for (id, _) in self.requests.drain() {
            out.events.push(AgentEvent::Withdrawn { id });
        }
        self.steers.clear();
        self.agents.clear();
    }

    /// End our turn: `error` only with [`End::Failed`].
    fn end(&mut self, end: End, error: Option<String>, out: &mut Out) {
        self.close_open(end, out);
        self.turn = false;
        self.interrupting = false;
        out.events.push(match end {
            End::Completed => AgentEvent::TurnCompleted,
            End::Interrupted => AgentEvent::TurnInterrupted,
            End::Failed => AgentEvent::TurnFailed(error.unwrap_or_default()),
        });
    }

    fn result(&mut self, event: &Value, out: &mut Out) {
        self.usage(event, out);
        self.busy = false;
        if !self.turn {
            return;
        }
        // A report the CLI answered by itself must not end a message it has not got to.
        let own = event["origin"]["kind"] != "task-notification";
        let aborted = text(&event["terminal_reason"]).starts_with("aborted");
        if self.interrupting || aborted {
            self.end(End::Interrupted, None, out);
            return;
        }
        if event["is_error"] == true {
            self.end(End::Failed, Some(error_text(event)), out);
            return;
        }
        self.answered |= own;
        // More is coming: a steering message, or a background sub-agent's report.
        let waiting =
            !self.steers.is_empty() || self.agents.values().any(|a| a.background && !a.ended);
        if self.answered && !waiting {
            self.end(End::Completed, None, out);
        }
    }

    /// The CLI's totals cover the whole conversation, sub-agents included: report the growth.
    fn usage(&mut self, event: &Value, out: &mut Out) {
        if !event["modelUsage"]
            .as_object()
            .is_some_and(|m| !m.is_empty())
        {
            return;
        }
        let now = totals(&event["modelUsage"]);
        let spent = match &self.used {
            // Smaller totals: the CLI started counting afresh.
            Some(before) if before.output_tokens <= now.output_tokens => Spend {
                input_tokens: now.input_tokens.saturating_sub(before.input_tokens),
                output_tokens: now.output_tokens - before.output_tokens,
                cached_tokens: now.cached_tokens.saturating_sub(before.cached_tokens),
                cost_micro_usd: now.cost_micro_usd.saturating_sub(before.cost_micro_usd),
            },
            Some(_) => now,
            // A resumed conversation whose earlier totals are unknown: this turn's tokens only.
            None => {
                let n = |k: &str| event["usage"][k].as_u64().unwrap_or(0);
                let cached = n("cache_read_input_tokens");
                Spend {
                    input_tokens: n("input_tokens") + cached + n("cache_creation_input_tokens"),
                    output_tokens: n("output_tokens"),
                    cached_tokens: cached,
                    cost_micro_usd: 0,
                }
            }
        };
        self.used = Some(now);
        if spent != Spend::default() {
            out.events.push(AgentEvent::Usage(spent));
        }
    }

    fn request(&mut self, event: &Value, out: &mut Out) {
        let id = text(&event["request_id"]);
        let request = &event["request"];
        match text(&request["subtype"]) {
            "can_use_tool" => {}
            // An MCP server asking the user for input: no way to show that here.
            "elicitation" => {
                out.frames.push(respond(id, json!({"action": "decline"})));
                return;
            }
            _ => {
                out.frames.push(json!({
                    "type": "control_response",
                    "response": {"subtype": "error", "request_id": id, "error": "Not supported"},
                }));
                return;
            }
        }
        if !self.turn {
            let body = json!({"behavior": "deny", "message": "The turn has ended.", "toolUseID": request["tool_use_id"]});
            out.frames.push(respond(id, body));
            return;
        }
        let (name, input) = (text(&request["tool_name"]), &request["input"]);
        let call = request["tool_use_id"].as_str().map(str::to_owned);
        let session = session_updates(name, &request["permission_suggestions"]);
        let approvable = !session.is_empty();
        self.requests.insert(
            id.to_owned(),
            Request {
                call: call.clone(),
                tool: name.to_owned(),
                input: input.clone(),
                session,
            },
        );
        if name == "AskUserQuestion" {
            out.events.push(AgentEvent::Question(question(id, input)));
            return;
        }
        let (tool, args) = self.tool(name, input);
        out.events.push(AgentEvent::Permission {
            id: id.to_owned(),
            call,
            summary: summary(name, &tool, &args),
            tool,
            session_approvable: approvable,
        });
    }

    /// wot's name and argument names for the CLI's tool.
    fn tool(&self, name: &str, input: &Value) -> (String, Value) {
        let tool = match name {
            "Bash" | "PowerShell" => "bash",
            "Read" => "read",
            "Write" => "write",
            "Edit" | "MultiEdit" | "NotebookEdit" => "edit",
            "Grep" => "grep",
            "Glob" => "glob",
            "WebSearch" => "websearch",
            "WebFetch" => "fetch",
            "Agent" | "Task" => "task",
            other => return (other.to_owned(), input.clone()),
        };
        let mut args = input.clone();
        if let Some(map) = args.as_object_mut()
            && let Some(path) = map
                .remove("file_path")
                .or_else(|| map.remove("notebook_path"))
        {
            let path = path
                .as_str()
                .map_or(path.clone(), |p| json!(self.relative(p)));
            map.insert("path".into(), path);
        }
        (tool.to_owned(), args)
    }

    fn relative(&self, path: &str) -> String {
        match Path::new(path).strip_prefix(&self.cwd) {
            Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
            _ => path.to_owned(),
        }
    }
}

fn wrap(child: &str, agent: &Agent, event: AgentEvent) -> AgentEvent {
    AgentEvent::Child {
        child: child.to_owned(),
        parent: agent.parent.clone(),
        title: agent.title.clone(),
        event: Box::new(event),
    }
}

fn unfinished(call: String) -> AgentEvent {
    AgentEvent::ToolFinished {
        call,
        ok: false,
        output: "[did not finish]".into(),
        diff: String::new(),
    }
}

/// Tools shown as something else: the todo list and questions.
fn hidden(name: &str) -> bool {
    matches!(
        name,
        "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet" | "AskUserQuestion"
    )
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn respond(id: &str, body: Value) -> Value {
    json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": id, "response": body},
    })
}

/// A version 4 UUID: the CLI tracks queued messages by it.
fn uuid() -> Result<String, WorkError> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| failed(format!("no random numbers: {e}")))?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(b));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// Sum of the CLI's per-model totals (`modelUsage`).
fn totals(models: &Value) -> Spend {
    let mut sum = Spend::default();
    for model in models.as_object().into_iter().flat_map(|m| m.values()) {
        let n = |k: &str| model[k].as_u64().unwrap_or(0);
        let cached = n("cacheReadInputTokens");
        sum.input_tokens += n("inputTokens") + cached + n("cacheCreationInputTokens");
        sum.cached_tokens += cached;
        sum.output_tokens += n("outputTokens");
        sum.cost_micro_usd += (model["costUSD"].as_f64().unwrap_or(0.0) * 1e6).round() as u64;
    }
    sum
}

/// Why a `result` failed, for the user.
pub(super) fn error_text(result: &Value) -> String {
    let mut detail = text(&result["result"]).to_owned();
    if detail.trim().is_empty() {
        let errors: Vec<&str> = list(&result["errors"]).iter().map(text).collect();
        detail = errors.join("; ");
    }
    if detail.trim().is_empty() {
        detail = text(&result["subtype"]).to_owned();
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("not logged in") || lower.contains("/login") {
        return "Claude Code is not signed in. Run `claude auth login` in a terminal.".into();
    }
    detail.chars().take(2000).collect()
}

fn output_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let parts: Vec<&str> = list(content)
        .iter()
        .filter_map(|b| match text(&b["type"]) {
            "text" => b["text"].as_str(),
            "image" => Some("[image]"),
            "tool_reference" => b["tool_name"].as_str(),
            _ => None,
        })
        .collect();
    let out = parts.join("\n");
    // A sub-agent's report comes wrapped in notes meant for the model, indented by two.
    match out.split_once("The report follows:\n") {
        Some((_, report)) => report
            .lines()
            .map(|l| l.strip_prefix("  ").unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n"),
        None => out,
    }
}

/// Unified diff hunks of a finished file change.
fn diff(call: &Call, details: &Value) -> String {
    if !matches!(call.name.as_str(), "Write" | "Edit" | "MultiEdit") {
        return String::new();
    }
    let hunks = list(&details["structuredPatch"]);
    if hunks.is_empty() {
        // A new file, or a sub-agent's change, which comes without the CLI's patch.
        return input_diff(&call.input);
    }
    let mut out = String::new();
    for hunk in hunks {
        let n = |k: &str| hunk[k].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            n("oldStart"),
            n("oldLines"),
            n("newStart"),
            n("newLines")
        ));
        for line in list(&hunk["lines"]).iter().map(text) {
            if out.len() + line.len() > DIFF_MAX_BYTES {
                out.push_str("\\ diff truncated\n");
                return out;
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The change a Write or Edit asks for, without reading the file.
fn input_diff(input: &Value) -> String {
    if let Some(content) = input["content"].as_str() {
        return text_diff("", content);
    }
    let edits = match input["edits"].as_array() {
        Some(edits) => edits.as_slice(),
        None => std::slice::from_ref(input),
    };
    edits
        .iter()
        .map(|e| {
            // Notebook cells come as `new_source`.
            let new = e["new_string"].as_str().or(e["new_source"].as_str());
            text_diff(text(&e["old_string"]), new.unwrap_or_default())
        })
        .collect()
}

/// What the user decides on.
fn summary(name: &str, tool: &str, args: &Value) -> String {
    let out = match tool {
        "bash" => text(&args["command"]).to_owned(),
        "write" | "edit" => format!("{}\n{}", text(&args["path"]), input_diff(args)),
        "fetch" => text(&args["url"]).to_owned(),
        _ if name == "ExitPlanMode" => text(&args["plan"]).to_owned(),
        _ => format!("{name} {args}"),
    };
    bound(&out, MAX_OUTPUT_BYTES)
}

/// The suggestions "allow for this session" applies, kept to the session. Empty: not offered.
fn session_updates(tool: &str, suggestions: &Value) -> Vec<Value> {
    let all = list(suggestions);
    let rules = all
        .iter()
        .any(|s| s["type"] == "addRules" && s["behavior"] == "allow");
    // Without a rule, only a file edit is covered by switching to accepting edits.
    let file = matches!(tool, "Write" | "Edit" | "MultiEdit" | "NotebookEdit");
    if !rules && !file {
        return Vec::new();
    }
    all.iter()
        .filter(|s| match text(&s["type"]) {
            "addRules" => s["behavior"] == "allow",
            "addDirectories" => true,
            "setMode" => !rules && s["mode"] == "acceptEdits",
            _ => false,
        })
        .map(|s| {
            let mut s = s.clone();
            s["destination"] = json!("session");
            s
        })
        .collect()
}

fn question(id: &str, input: &Value) -> WorkQuestion {
    let prompts = list(&input["questions"])
        .iter()
        .map(|q| WorkPrompt {
            header: text(&q["header"]).to_owned(),
            question: text(&q["question"]).to_owned(),
            options: list(&q["options"])
                .iter()
                .map(|o| WorkOption {
                    label: text(&o["label"]).to_owned(),
                    description: text(&o["description"]).to_owned(),
                })
                .collect(),
            multiple: q["multiSelect"] == true,
        })
        .collect();
    WorkQuestion {
        id: id.to_owned(),
        prompts,
    }
}
