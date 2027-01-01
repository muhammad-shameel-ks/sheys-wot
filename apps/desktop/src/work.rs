//! Work: projects, workspaces and coding agents, as the daemon lists them.
//!
//! State and the folding of `work` replies live here, the screens in `work_page.rs`, the family of
//! agents in `lineage.rs`. A coding agent is a session with `kind = "work"`: its transcript,
//! approvals, queue and todos are the chat's, and only what is special about it is kept here.

use crate::shell::{Section, StatusFilter};
use crate::*;
use serde_json::{Value, json};

/// The agents Work can drive, in the order they are offered.
const PROVIDERS: [&str; 2] = ["claude-code", "opencode"];
pub(crate) const MODES: [(&str, &str, &str); 3] = [
    ("ask", "Ask", "Asks before edits and commands"),
    (
        "auto",
        "Auto",
        "Edits files in the workspace, asks for the rest",
    ),
    ("yolo", "Yolo", "Never asks"),
];

// ---------------------------------------------------------------- what the daemon lists

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub is_git: bool,
    pub default_base: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Workspace {
    pub id: String,
    pub project: String,
    pub title: String,
    pub path: String,
    pub branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Agent {
    pub session: String,
    pub workspace: String,
    pub title: String,
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: String,
    pub status: String,
    /// The chat or agent that started it.
    pub parent: Option<String>,
    /// The CLI's own sub-agent: read only.
    pub native: bool,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

fn opt(v: &Value, key: &str) -> Option<String> {
    Some(get_str(v, key)).filter(|x| !x.is_empty())
}

fn parse_project(v: &Value) -> Project {
    Project {
        id: get_str(v, "id"),
        name: get_str(v, "name"),
        path: get_str(v, "path"),
        is_git: get(v, "is_git").as_bool().unwrap_or(false),
        default_base: opt(v, "default_base"),
    }
}

fn parse_workspace(v: &Value) -> Workspace {
    Workspace {
        id: get_str(v, "id"),
        project: get_str(v, "project"),
        title: get_str(v, "title"),
        path: get_str(v, "path"),
        branch: opt(v, "branch"),
    }
}

fn parse_agent(v: &Value) -> Agent {
    Agent {
        session: get_str(v, "session"),
        workspace: get_str(v, "workspace"),
        title: get_str(v, "title"),
        provider: get_str(v, "provider"),
        model: opt(v, "model"),
        // The protocol spells it `x_high`, the model pickers `xhigh`.
        effort: opt(v, "effort").map(|e| e.replace("x_high", "xhigh")),
        mode: get_str(v, "mode"),
        status: get_str(v, "status"),
        parent: opt(v, "parent"),
        native: get(v, "native").as_bool().unwrap_or(false),
        error: opt(v, "error"),
        created_at_ms: get_i64(v, "created_at_ms"),
        updated_at_ms: get_i64(v, "updated_at_ms"),
    }
}

/// The one status a row shows, least to most urgent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Status {
    #[default]
    Idle,
    /// Finished since the user last looked.
    Done,
    Running,
    Failed,
    NeedsYou,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Idle => "Idle",
            Status::Done => "Done",
            Status::Running => "Running",
            Status::Failed => "Failed",
            Status::NeedsYou => "Needs you",
        }
    }
}

// ---------------------------------------------------------------- questions

/// A question an agent waits on, with the answer being put together.
#[derive(Clone, Debug)]
pub(crate) struct Question {
    pub id: String,
    pub prompts: Vec<Prompt>,
    /// The answer is on its way.
    pub sent: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Prompt {
    pub header: String,
    pub question: String,
    /// Label and description.
    pub options: Vec<(String, String)>,
    pub multiple: bool,
    pub picked: Vec<usize>,
    pub other: TextEdit,
}

impl Prompt {
    /// Chosen labels and free text, as the daemon wants them.
    pub fn answer(&self) -> Vec<String> {
        let typed = self.other.text.trim();
        self.picked
            .iter()
            .filter_map(|i| self.options.get(*i).map(|o| o.0.clone()))
            .chain((!typed.is_empty()).then(|| typed.to_string()))
            .collect()
    }
}

impl Question {
    pub fn answered(&self) -> bool {
        self.prompts.iter().all(|p| !p.answer().is_empty())
    }
}

pub(crate) fn parse_question(v: &Value) -> Question {
    let list = |v: &Value, key: &str| get(v, key).as_array().cloned().unwrap_or_default();
    Question {
        id: get_str(v, "id"),
        prompts: list(v, "prompts")
            .iter()
            .map(|p| Prompt {
                header: get_str(p, "header"),
                question: get_str(p, "question"),
                options: list(p, "options")
                    .iter()
                    .map(|o| (get_str(o, "label"), get_str(o, "description")))
                    .collect(),
                multiple: get(p, "multiple").as_bool().unwrap_or(false),
                picked: Vec::new(),
                other: TextEdit::new(""),
            })
            .collect(),
        sent: false,
    }
}

/// `question_requested` / `question_resolved` of a session; whether anything changed.
pub(crate) fn fold_question(ses: &mut Session, kind: &str, ev: &Value) -> bool {
    if kind == "question_requested" {
        let q = parse_question(get(ev, "question"));
        ses.questions.retain(|x| x.id != q.id);
        ses.questions.push(q);
        ses.status = "awaiting_approval".into();
        return true;
    }
    let id = get_str(ev, "id");
    let asked = ses.questions.iter().position(|q| q.id == id);
    let asked = asked.map(|i| ses.questions.remove(i));
    let answers = get(ev, "answers").as_array();
    let detail = answers.into_iter().flatten().enumerate().map(|(i, a)| {
        let picked: Vec<&str> = a
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|x| x.as_str())
            .collect();
        match asked.as_ref().and_then(|q| q.prompts.get(i)) {
            Some(p) => format!("{}\n{}", p.question, picked.join(", ")),
            None => picked.join(", "),
        }
    });
    ses.items.push(Item::Notice {
        key: format!("notice/question-{id}"),
        kind: "question".into(),
        title: if answers.is_some() {
            "You answered".into()
        } else {
            "Question closed without an answer".into()
        },
        detail: detail.collect::<Vec<_>>().join("\n\n"),
    });
    if ses.status == "awaiting_approval" && ses.questions.is_empty() && ses.approvals.is_empty() {
        ses.status = "running".into();
    }
    true
}

fn prompt_mut<'a>(s: &'a mut State, sid: &str, qid: &str, i: usize) -> Option<&'a mut Prompt> {
    let ses = s.session_mut(sid)?;
    let q = ses.questions.iter_mut().find(|q| q.id == qid)?;
    q.prompts.get_mut(i)
}

pub(crate) fn pick_option(s: &mut State, sid: &str, qid: &str, i: usize, option: usize) {
    let Some(p) = prompt_mut(s, sid, qid, i) else {
        return;
    };
    if let Some(at) = p.picked.iter().position(|x| *x == option) {
        p.picked.remove(at);
        return;
    }
    if !p.multiple {
        // One answer: an option replaces another option and typed text.
        p.picked.clear();
        p.other.clear();
    }
    p.picked.push(option);
    p.picked.sort_unstable();
}

/// The free-text field of a prompt, for the text input's edit hook.
pub(crate) fn other_mut<'a>(s: &'a mut State, sid: &str, qid: &str, i: usize) -> &'a mut TextEdit {
    if prompt_mut(s, sid, qid, i).is_none() {
        return &mut s.work.scratch;
    }
    let p = prompt_mut(s, sid, qid, i).expect("checked above");
    if !p.multiple {
        p.picked.clear();
    }
    &mut p.other
}

/// Send the answers put together so far, or decline.
pub(crate) fn answer(s: &mut State, sid: &str, qid: &str, decline: bool) {
    let Some(ses) = s.session_mut(sid) else {
        return;
    };
    let Some(q) = ses.questions.iter_mut().find(|q| q.id == qid) else {
        return;
    };
    if q.sent || (!decline && !q.answered()) {
        return;
    }
    q.sent = true;
    let answers: Option<Vec<Vec<String>>> =
        (!decline).then(|| q.prompts.iter().map(Prompt::answer).collect());
    request(
        s,
        "work_answer",
        &format!("{sid}\n{qid}"),
        json!({ "type": "answer_question", "session": sid, "question": qid, "answers": answers }),
    );
}

// ---------------------------------------------------------------- state

/// Where the next agent works.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Place {
    Local,
    #[default]
    NewWorktree,
    /// A worktree of a branch that exists; `None` until one is picked.
    Branch(Option<String>),
    Workspace(String),
}

/// The New workspace screen. Agent, model, effort and text are the composer's own state.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Form {
    pub project: Option<String>,
    pub place: Place,
    /// What a new worktree starts from; `None` = the project's default.
    pub base: Option<String>,
}

/// A menu above the composer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picker {
    Project,
    Place,
    Base,
    Branch,
    Mode,
}

/// What a row menu acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Project(String),
    Workspace(String),
    Agent(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Menu {
    pub target: Target,
    pub index: usize,
}

/// The daemon would lose work by archiving; the user decides.
#[derive(Clone, Debug)]
pub(crate) struct ArchiveAsk {
    pub workspace: String,
    pub warnings: Vec<String>,
    pub busy: bool,
}

/// A `start_work` on its way.
#[derive(Clone, Debug)]
pub(crate) struct Starting {
    pub req: String,
    pub what: String,
    op: Value,
}

#[derive(Default)]
pub(crate) struct WorkState {
    pub projects: Vec<Project>,
    pub workspaces: Vec<Workspace>,
    /// Oldest first.
    pub agents: Vec<Agent>,
    /// A list has arrived.
    pub loaded: bool,
    /// The daemon predates Work.
    pub unsupported: bool,
    listing: bool,
    /// Something changed while a list was on its way.
    stale: bool,
    /// Agent -> `updated_at_ms` when the user last saw it (`desktop.json` `work_seen`).
    pub seen: HashMap<String, i64>,
    /// Last choices per project, and the last project under `""` (`desktop.json` `work_choices`).
    choices: serde_json::Map<String, Value>,
    /// The agent Work shows when the section is opened again.
    last: Option<String>,
    /// What was open before Work.
    back: Option<Sel>,
    pub form: Form,
    pub mode_pick: Option<String>,
    pub starting: Option<Starting>,
    /// A start whose answer was lost with the connection: trying it again must not do it twice.
    lost: Option<Value>,
    /// Why the last start or add failed; stays until the next try.
    pub problem: Option<String>,
    pub branches: HashMap<String, Vec<String>>,
    pub picker: Option<Picker>,
    pub query: TextEdit,
    pub status: StatusFilter,
    /// Projects whose workspaces are folded away in the panel.
    pub folded: HashSet<String>,
    pub menu: Option<Menu>,
    /// Workspace being renamed in the panel.
    pub rename: Option<String>,
    pub rename_draft: TextEdit,
    pub archive: Option<ArchiveAsk>,
    /// The family tree is open, with this row under the keyboard.
    pub tree: Option<usize>,
    scratch: TextEdit,
}

pub(crate) fn project<'a>(s: &'a State, id: &str) -> Option<&'a Project> {
    s.work.projects.iter().find(|p| p.id == id)
}

pub(crate) fn workspace<'a>(s: &'a State, id: &str) -> Option<&'a Workspace> {
    s.work.workspaces.iter().find(|w| w.id == id)
}

pub(crate) fn agent<'a>(s: &'a State, session: &str) -> Option<&'a Agent> {
    s.work.agents.iter().find(|a| a.session == session)
}

/// The coding agent on screen.
pub(crate) fn current(s: &State) -> Option<&Agent> {
    match &s.sel {
        Sel::Session(id) => agent(s, id),
        Sel::Draft => None,
    }
}

/// The New workspace screen is on screen: the draft starts an agent, not a chat.
pub(crate) fn composing(s: &State) -> bool {
    s.shell.section == Section::Work && s.sel == Sel::Draft
}

/// The content beside the panel belongs to Work.
pub(crate) fn in_view(s: &State) -> bool {
    composing(s) || s.cur().is_some_and(is_work)
}

pub(crate) fn is_work(ses: &Session) -> bool {
    ses.kind.as_deref() == Some("work")
}

pub(crate) fn status_of(s: &State, a: &Agent) -> Status {
    match a.status.as_str() {
        "awaiting_approval" | "paused" => Status::NeedsYou,
        "running" => Status::Running,
        _ if a.error.is_some() => Status::Failed,
        // Its parent reads a native sub-agent's result; nobody has to look at it.
        _ if !a.native
            && s.work
                .seen
                .get(&a.session)
                .is_none_or(|t| *t < a.updated_at_ms) =>
        {
            Status::Done
        }
        _ => Status::Idle,
    }
}

pub(crate) fn workspace_status(s: &State, id: &str) -> Status {
    let agents = s.work.agents.iter().filter(|a| a.workspace == id);
    agents.map(|a| status_of(s, a)).max().unwrap_or_default()
}

/// How many agents wait for the user (the rail badge).
pub(crate) fn waiting(s: &State) -> usize {
    let agents = s.work.agents.iter();
    agents
        .filter(|a| status_of(s, a) == Status::NeedsYou)
        .count()
}

// ---------------------------------------------------------------- talking to the daemon

/// Send `op`, remembering what its answer is for. A send that fails is answered here.
fn request(s: &mut State, kind: &str, arg: &str, op: Value) -> String {
    let req = s.next_req();
    s.pending.insert(req.clone(), (kind.into(), arg.into()));
    if !send_op_with_id(s, req.clone(), op) {
        s.pending.remove(&req);
        failed(s, kind, arg, "Not connected. Nothing was changed.");
    }
    req
}

/// Ask for everything in Work, at most one request at a time.
pub(crate) fn refresh(s: &mut State) {
    if !s.connected || s.work.unsupported {
        return;
    }
    if std::mem::replace(&mut s.work.listing, true) {
        s.work.stale = true;
        return;
    }
    request(s, "work_list", "", json!({ "type": "list_work" }));
}

pub(crate) fn on_connected(s: &mut State) {
    s.work.listing = false;
    s.work.stale = false;
    s.work.unsupported = false;
    refresh(s);
}

/// The connection is gone: nothing on its way will be answered. (The draft is put back by
/// `attachments::restore_all`.)
pub(crate) fn on_disconnected(s: &mut State) {
    if let Some(start) = s.work.starting.take() {
        s.work.lost = Some(start.op);
        s.work.problem = Some("The connection to wotd was lost. Send it again to check.".into());
    }
    if let Some(ask) = s.work.archive.as_mut() {
        ask.busy = false;
    }
    for q in s.sessions.iter_mut().flat_map(|x| x.questions.iter_mut()) {
        q.sent = false;
    }
}

/// An error that only says the daemon is too old for Work is not worth a red line.
pub(crate) fn too_old(s: &mut State, message: &str) -> bool {
    let old = s.work.listing && !s.work.loaded && message.contains("list_work");
    if old {
        s.work.unsupported = true;
        s.work.listing = false;
        s.pending.retain(|_, (kind, _)| kind != "work_list");
    }
    old
}

/// `work`, `work_changed`, `branches`, `work_started`, `work_archive`; whether anything changed.
pub(crate) fn handle(s: &mut State, msg: &Value) -> bool {
    let req = get_str(msg, "req_id");
    match get_str(msg, "type").as_str() {
        "work_changed" => {
            refresh(s);
            false
        }
        "work" => {
            let asked = s.pending.remove(&req);
            let changed = fold_list(s, msg);
            match asked.as_ref().map(|(kind, arg)| (kind.as_str(), arg)) {
                Some(("work_list", _)) => {
                    s.work.listing = false;
                    if std::mem::take(&mut s.work.stale) {
                        refresh(s);
                    }
                }
                Some(("work_add", path)) => {
                    // The daemon may have cleaned the path: then it is the newest project.
                    let added = s.work.projects.iter().find(|p| p.path == *path);
                    if let Some(id) = added.or(s.work.projects.last()).map(|p| p.id.clone())
                        && composing(s)
                    {
                        select_project(s, &id);
                    }
                }
                _ => {}
            }
            changed
        }
        "branches" => {
            let Some((_, project)) = s.pending.remove(&req) else {
                return false;
            };
            let list = get(msg, "branches").as_array().cloned().unwrap_or_default();
            let names = list.iter().filter_map(|b| b.as_str().map(str::to_string));
            s.work.branches.insert(project, names.collect());
            true
        }
        "work_started" => started(s, &req, msg),
        "work_archive" => {
            let Some((_, id)) = s.pending.remove(&req) else {
                return false;
            };
            if get(msg, "archived").as_bool().unwrap_or(false) {
                s.work.archive = None;
                forget_workspace(s, &id);
                refresh(s);
            } else {
                let list = get(msg, "warnings").as_array().cloned().unwrap_or_default();
                s.work.archive = Some(ArchiveAsk {
                    workspace: id,
                    warnings: list
                        .iter()
                        .filter_map(|w| w.as_str().map(str::to_string))
                        .collect(),
                    busy: false,
                });
            }
            true
        }
        _ => false,
    }
}

fn fold_list(s: &mut State, msg: &Value) -> bool {
    let list = |key: &str| get(msg, key).as_array().map(Vec::as_slice).unwrap_or(&[]);
    let projects: Vec<Project> = list("projects").iter().map(parse_project).collect();
    let workspaces: Vec<Workspace> = list("workspaces").iter().map(parse_workspace).collect();
    let mut agents: Vec<Agent> = list("agents").iter().map(parse_agent).collect();
    agents.sort_by_key(|a| a.created_at_ms);
    let same = s.work.loaded
        && projects == s.work.projects
        && workspaces == s.work.workspaces
        && agents == s.work.agents;
    s.work.loaded = true;
    s.work.projects = projects;
    s.work.workspaces = workspaces;
    s.work.agents = agents;
    if let Some(id) = current(s).map(|a| a.session.clone()) {
        // Also after a reconnect: carry on where the transcript stopped.
        subscribe(s, &id);
    } else if s.cur().is_some_and(is_work) {
        // The open agent was archived elsewhere.
        open_new(s, None);
    }
    if composing(s) {
        let gone = |id: &String| project(s, id).is_none();
        let lost_place =
            matches!(&s.work.form.place, Place::Workspace(w) if workspace(s, w).is_none());
        if s.work.form.project.as_ref().is_none_or(gone) || lost_place {
            reset_form(s, None);
        }
    }
    !same
}

/// A request was refused, or never left.
pub(crate) fn failed(s: &mut State, kind: &str, arg: &str, why: &str) {
    match kind {
        "work_list" => s.work.listing = false,
        "work_start" => {
            s.work.starting = None;
            s.work.problem = Some(why.to_string());
            s.error_note.clear();
        }
        "work_add" => {
            s.work.problem = Some(why.to_string());
            s.error_note.clear();
        }
        "work_branches" => {
            s.work.branches.insert(arg.to_string(), Vec::new());
        }
        "work_archive" => {
            s.work.archive = None;
            set_error_note(s, why);
        }
        "work_answer" => {
            if let Some((sid, qid)) = arg.split_once('\n')
                && let Some(ses) = s.session_mut(sid)
                && let Some(q) = ses.questions.iter_mut().find(|q| q.id == qid)
            {
                q.sent = false;
            }
            set_error_note(s, why);
        }
        // Names shown early are put right by the next list.
        _ => {
            set_error_note(s, why);
            refresh(s);
        }
    }
}

/// An `ack`; whether anything changed.
pub(crate) fn acked(s: &mut State, kind: &str, arg: &str) -> bool {
    if kind != "work_archive_agent" {
        return false;
    }
    let open = current(s).is_some_and(|a| a.session == arg);
    let workspace = agent(s, arg).map(|a| a.workspace.clone());
    s.work.agents.retain(|a| a.session != arg);
    if open {
        open_workspace(s, &workspace.unwrap_or_default());
    }
    refresh(s);
    true
}

// ---------------------------------------------------------------- opening things

/// The Work section was pressed: back to where the user was in it.
pub(crate) fn enter(s: &mut State) {
    if in_view(s) {
        return;
    }
    match s.work.last.clone().filter(|id| agent(s, id).is_some()) {
        Some(id) => open_session_by_id(s, &id),
        None => open_new(s, None),
    }
}

/// Another panel section was pressed: back to the conversation that was open before Work.
pub(crate) fn leave(s: &mut State) {
    if !in_view(s) {
        return;
    }
    close_popups(s);
    panes::hide(s);
    match s.work.back.take() {
        Some(Sel::Session(id)) if s.session(&id).is_some() => open_session_by_id(s, &id),
        _ => new_chat(s),
    }
}

fn remember_back(s: &mut State) {
    if !in_view(s) {
        s.work.back = Some(s.sel.clone());
    }
}

fn close_popups(s: &mut State) {
    s.work.menu = None;
    s.work.picker = None;
    s.work.tree = None;
}

/// `open_session_by_id` is about to show `id`. Only a coding agent needs anything.
pub(crate) fn prepare_open(s: &mut State, id: &str) {
    let Some(a) = agent(s, id).cloned() else {
        close_popups(s);
        panes::hide(s);
        return;
    };
    remember_back(s);
    close_popups(s);
    s.work.last = Some(id.to_string());
    s.work.mode_pick = None;
    s.work.problem = None;
    subscribe(s, id);
    panes::show(s, &a.workspace);
    panes::open_agent(s, &a.workspace, &a.session);
}

/// Follow an agent's transcript. From its first event, because snapshots carry no tool calls;
/// after a reconnect, from the last one seen.
pub(crate) fn subscribe(s: &mut State, id: &str) {
    let seq = s.session(id).filter(|x| !x.items_evicted).map(|x| x.seq);
    if seq.is_some() && (s.subscribed.contains(id) || !s.connected) {
        return;
    }
    if seq.is_none() {
        let Some(a) = agent(s, id) else { return };
        let ses = Session {
            id: id.to_string(),
            bot: s.default_bot(),
            kind: Some("work".into()),
            title: Some(a.title.clone()),
            status: a.status.clone(),
            ..Default::default()
        };
        s.sessions.retain(|x| x.id != id);
        s.sessions.push(ses);
    }
    if s.connected {
        s.subscribed.insert(id.to_string());
        let op = json!({ "type": "subscribe", "session": id, "since_seq": seq.unwrap_or(0) });
        let _ = send_op(s, op);
    }
}

/// The New workspace screen, for `project` (else the last one used).
pub(crate) fn open_new(s: &mut State, project: Option<&str>) {
    remember_back(s);
    // `new_chat` resets everything a fresh composer needs, then the draft becomes Work's.
    panes::hide(s);
    new_chat(s);
    shell::set_section(s, Section::Work);
    close_popups(s);
    s.work.problem = None;
    reset_form(s, project);
}

fn reset_form(s: &mut State, wanted: Option<&str>) {
    let last = s.work.choices.get("").and_then(Value::as_str);
    let id = wanted
        .or(last)
        .filter(|id| project(s, id).is_some())
        .or(s.work.projects.first().map(|p| p.id.as_str()))
        .map(str::to_string);
    match id {
        Some(id) => select_project(s, &id),
        None => s.work.form = Form::default(),
    }
}

/// Start an agent in a workspace that exists.
pub(crate) fn open_in_workspace(s: &mut State, id: &str) {
    let Some(w) = workspace(s, id).cloned() else {
        return open_new(s, None);
    };
    open_new(s, Some(&w.project));
    s.work.form.place = Place::Workspace(w.id);
}

/// A workspace row: the agent that most needs a look, else the latest, else an empty workspace.
pub(crate) fn open_workspace(s: &mut State, id: &str) {
    let best = s
        .work
        .agents
        .iter()
        .filter(|a| a.workspace == id)
        .max_by_key(|a| {
            let status = status_of(s, a);
            (status == Status::NeedsYou, !a.native, a.updated_at_ms)
        })
        .map(|a| a.session.clone());
    match best {
        Some(sid) => open_session_by_id(s, &sid),
        None => open_in_workspace(s, id),
    }
}

/// Once per poll: the agent on screen counts as seen, and a long transcript builds only its tail.
pub(crate) fn tick(s: &mut State) -> bool {
    let Some(a) = current(s) else { return false };
    let (id, updated, idle) = (a.session.clone(), a.updated_at_ms, a.status == "idle");
    let mut changed = false;
    if s.work.seen.get(&id).is_none_or(|t| *t < updated) {
        s.work.seen.insert(id.clone(), updated);
        if idle {
            save_seen(s);
        }
        changed = true;
    }
    // Rows leave at the top only while the reader is at the bottom.
    if scroll_at_bottom(s)
        && let Some(ses) = s.session_mut(&id)
        && ses.items.len() > ses.visible_from + 3 * TRANSCRIPT_WINDOW_ITEMS
    {
        ses.visible_from = ses.items.len() - TRANSCRIPT_WINDOW_ITEMS;
        changed = true;
    }
    changed
}

// ---------------------------------------------------------------- starting agents

/// The agents the composer may offer: the open one's own, or the ones that can be started.
/// `None` outside Work.
pub(crate) fn providers(s: &State) -> Option<Vec<&str>> {
    if let Some(a) = current(s) {
        return Some(vec![a.provider.as_str()]);
    }
    composing(s).then(|| {
        let ready = startable(s);
        // Nothing known yet, or nothing installed: the screen says so, the picker shows both.
        if ready.is_empty() {
            PROVIDERS.to_vec()
        } else {
            ready
        }
    })
}

fn startable(s: &State) -> Vec<&'static str> {
    let ready = |id: &&str| s.providers.iter().any(|p| p.id == *id && p.ready && !p.off);
    PROVIDERS.into_iter().filter(ready).collect()
}

/// The daemon looked and found no coding agent it can start.
pub(crate) fn no_agent(s: &State) -> bool {
    !s.providers.is_empty() && !s.providers_loading && startable(s).is_empty()
}

/// The composer's model state for an agent without a pick of its own.
pub(crate) fn model_state(s: &State, sid: &str) -> Option<SessionModelState> {
    let a = agent(s, sid)?;
    Some(SessionModelState {
        provider: Some(a.provider.clone()),
        model: a.model.clone(),
        effort: Some(a.effort.clone().unwrap_or_else(|| "auto".into())),
    })
}

/// The open agent runs its CLI's default model, whose name the daemon does not know.
pub(crate) fn model_unknown(s: &State) -> bool {
    s.draft_model.is_none() && current(s).is_some_and(|a| a.model.is_none())
}

pub(crate) fn mode(s: &State) -> &str {
    let now = s.work.mode_pick.as_deref();
    now.or(current(s).map(|a| a.mode.as_str())).unwrap_or("ask")
}

fn effort_wire(s: &State) -> String {
    let wire = active_effort_wire(s).unwrap_or_else(|| "auto".into());
    wire.replace("xhigh", "x_high")
}

/// `TurnOptions` of a message to the open agent: what the composer shows.
pub(crate) fn turn_options(s: &State) -> Value {
    let mut options = json!({ "effort": effort_wire(s), "mode": mode(s) });
    if let Some(m) = &s.draft_model {
        options["models"] = json!([m]);
    }
    options
}

pub(crate) fn select_project(s: &mut State, id: &str) {
    let Some(p) = project(s, id) else { return };
    let is_git = p.is_git;
    let saved = s.work.choices.get(id).cloned().unwrap_or(Value::Null);
    s.work.form = Form {
        project: Some(id.to_string()),
        place: if is_git && get_str(&saved, "place") != "local" {
            Place::NewWorktree
        } else {
            Place::Local
        },
        base: opt(&saved, "base"),
    };
    let known = opt(&saved, "provider").filter(|p| startable(s).contains(&p.as_str()));
    let model = known.as_ref().and_then(|_| opt(&saved, "model"));
    let first = startable(s).first().copied().unwrap_or(PROVIDERS[0]);
    s.draft_provider = Some(known.unwrap_or_else(|| first.to_string()));
    s.draft_model = model;
    s.draft_effort = Some(opt(&saved, "effort").unwrap_or_else(|| "auto".into()));
    s.work.mode_pick = opt(&saved, "mode");
    s.work.picker = None;
}

fn save_choices(s: &mut State) {
    let Some(id) = s.work.form.project.clone() else {
        return;
    };
    let mut saved = s
        .work
        .choices
        .get(&id)
        .cloned()
        .unwrap_or_else(|| json!({}));
    match s.work.form.place {
        Place::Local => saved["place"] = json!("local"),
        Place::NewWorktree => saved["place"] = json!("worktree"),
        // One-off places say nothing about the next workspace.
        Place::Branch(_) | Place::Workspace(_) => {}
    }
    saved["base"] = json!(s.work.form.base);
    saved["provider"] = json!(active_provider(s));
    saved["model"] = json!(picker_chosen_model(s));
    saved["effort"] = json!(active_effort_wire(s).unwrap_or_else(|| "auto".into()));
    saved["mode"] = json!(mode(s));
    s.work.choices.insert(id.clone(), saved);
    s.work.choices.insert(String::new(), json!(id));
    save_desktop("work_choices", Value::Object(s.work.choices.clone()));
}

fn save_seen(s: &mut State) {
    if s.work.loaded {
        let agents = &s.work.agents;
        s.work
            .seen
            .retain(|id, _| agents.iter().any(|a| a.session == *id));
    }
    save_desktop("work_seen", json!(s.work.seen));
}

fn save_desktop(key: &str, value: Value) {
    if cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let path = desktop_config_path();
    let mut map = read_desktop_map(&path);
    map.insert(key.to_string(), value);
    let _ = write_desktop_map(&path, &map);
}

pub(crate) fn load_at(s: &mut State, path: &std::path::Path) {
    let map = read_desktop_map(path);
    if let Some(Value::Object(choices)) = map.get("work_choices") {
        s.work.choices = choices.clone();
    }
    if let Some(Value::Object(seen)) = map.get("work_seen") {
        let seen = seen
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_i64()?)));
        s.work.seen = seen.collect();
    }
}

/// Whether Send can do anything: text starts an agent, no text makes just the workspace.
pub(crate) fn can_start(s: &State, has_text: bool) -> bool {
    s.work.starting.is_none()
        && s.work.form.project.is_some()
        && match s.work.form.place {
            Place::Branch(None) => false,
            Place::Workspace(_) => has_text,
            _ => true,
        }
}

/// Send on the New workspace screen.
pub(crate) fn start(s: &mut State, text: String) {
    let has_text = !text.is_empty() || !s.attach.files.is_empty();
    if !can_start(s, has_text) || !attachments::sendable(s) {
        return;
    }
    if has_text && no_agent(s) {
        // The line above the composer says what to do.
        return;
    }
    let form = s.work.form.clone();
    let placement = match &form.place {
        Place::Local => json!({ "type": "local" }),
        Place::NewWorktree => json!({ "type": "new_worktree", "base": form.base }),
        Place::Branch(b) => json!({ "type": "existing_branch", "branch": b }),
        Place::Workspace(id) => json!({ "type": "workspace", "id": id }),
    };
    save_choices(s);
    let files = std::mem::take(&mut s.attach.files);
    let agent = has_text.then(|| {
        attachments::with_files(
            json!({
                "provider": active_provider(s), "model": picker_chosen_model(s),
                "effort": effort_wire(s), "mode": mode(s), "text": text,
            }),
            &files,
        )
    });
    let mut op = json!({
        "type": "start_work", "project": form.project, "placement": placement, "agent": agent,
        "idempotency_key": uid(),
    });
    if let Some(lost) = s.work.lost.take() {
        let key = op["idempotency_key"].clone();
        op["idempotency_key"] = lost["idempotency_key"].clone();
        if op != lost {
            op["idempotency_key"] = key;
        }
    }
    let req = s.next_req();
    attachments::hold(s, &req, &files);
    s.draft.clear();
    s.work.problem = None;
    s.work.picker = None;
    close_panels(s);
    s.pending
        .insert(req.clone(), ("work_start".into(), String::new()));
    s.work.starting = Some(Starting {
        req: req.clone(),
        what: match &form.place {
            Place::NewWorktree | Place::Branch(_) => "Making the worktree\u{2026}".into(),
            _ if has_text => "Starting the agent\u{2026}".into(),
            _ => "Opening the folder\u{2026}".into(),
        },
        op: op.clone(),
    });
    if !send_op_with_id(s, req.clone(), op) {
        s.pending.remove(&req);
        attachments::restore(s, &req);
        failed(
            s,
            "work_start",
            "",
            "Not connected to wotd. Nothing was started.",
        );
    }
}

fn started(s: &mut State, req: &str, msg: &Value) -> bool {
    s.pending.remove(req);
    attachments::answered(s, req);
    let ours = s.work.starting.take_if(|x| x.req == req).is_some();
    // Known at once, so it can open before the next list.
    let w = parse_workspace(get(msg, "workspace"));
    let wid = w.id.clone();
    s.work.workspaces.retain(|x| x.id != w.id);
    s.work.workspaces.insert(0, w);
    let a = Some(get(msg, "agent"))
        .filter(|a| a.is_object())
        .map(parse_agent);
    let sid = a.as_ref().map(|a| a.session.clone());
    if let Some(a) = a {
        s.work.agents.retain(|x| x.session != a.session);
        s.work.agents.push(a);
    }
    // The user may have gone elsewhere meanwhile: then it just appears in the panel.
    if ours && composing(s) {
        match sid {
            Some(sid) => open_session_by_id(s, &sid),
            None => open_in_workspace(s, &wid),
        }
    }
    refresh(s);
    true
}

pub(crate) fn add_folder(_s: &mut State, tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Add a project folder".into(),
        confirm_label: Some("Add".into()),
        ..Default::default()
    };
    tx.open_folder(options, |s: &mut State, answer, _tx| match answer {
        Ok(Some(path)) => {
            s.work.problem = None;
            s.work.picker = None;
            let path = path.to_string_lossy().into_owned();
            request(
                s,
                "work_add",
                &path,
                json!({ "type": "add_project", "path": path }),
            );
        }
        Ok(None) => {}
        Err(e) => s.work.problem = Some(format!("The folder picker did not open: {e}")),
    });
}

pub(crate) fn request_branches(s: &mut State) {
    let Some(id) = s.work.form.project.clone() else {
        return;
    };
    // Asked every time the menu opens; the last answer shows meanwhile.
    let op = json!({ "type": "list_branches", "project": id });
    request(s, "work_branches", &id, op);
}

// ---------------------------------------------------------------- row actions

pub(crate) fn remove_project(s: &mut State, id: &str) {
    let op = json!({ "type": "remove_project", "project": id });
    request(s, "work_remove", id, op);
}

pub(crate) fn archive_agent(s: &mut State, id: &str) {
    let op = json!({ "type": "archive_work_agent", "session": id });
    request(s, "work_archive_agent", id, op);
}

pub(crate) fn archive_workspace(s: &mut State, id: &str, force: bool) {
    if let Some(ask) = s.work.archive.as_mut() {
        ask.busy = true;
    }
    let op = json!({ "type": "archive_workspace", "workspace": id, "force": force });
    request(s, "work_archive", id, op);
}

fn forget_workspace(s: &mut State, id: &str) {
    let open = current(s).is_some_and(|a| a.workspace == id)
        || (composing(s) && s.work.form.place == Place::Workspace(id.to_string()));
    panes::forget(s, id);
    s.work.workspaces.retain(|w| w.id != id);
    s.work.agents.retain(|a| a.workspace != id);
    if open {
        open_new(s, None);
    }
}

pub(crate) fn begin_rename(s: &mut State, id: &str, tx: &mut Tx) {
    let Some(w) = workspace(s, id) else { return };
    s.work.rename_draft = TextEdit::new(w.title.clone());
    s.work.rename_draft.anchor = 0;
    s.work.rename_draft.focus = s.work.rename_draft.text.len();
    s.work.rename_draft.focused = true;
    s.work.rename = Some(id.to_string());
    tx.focus(format!("work-rename/{id}"), false);
}

pub(crate) fn commit_rename(s: &mut State) {
    let Some(id) = s.work.rename.take() else {
        return;
    };
    let title = s.work.rename_draft.text.trim().to_string();
    let Some(w) = s.work.workspaces.iter_mut().find(|w| w.id == id) else {
        return;
    };
    if title.is_empty() || title == w.title {
        return;
    }
    w.title = title.clone();
    let op = json!({ "type": "rename_workspace", "workspace": id, "title": title });
    request(s, "work_rename", &id, op);
}
