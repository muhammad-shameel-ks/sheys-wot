//! Conversations kept open with an agent CLI between model steps.
//!
//! The event log stays the truth: a kept conversation is only a shortcut. It is reused when the
//! next request is exactly what the CLI has already seen plus new messages, and thrown away
//! otherwise (compaction, rewind, another model, changed tools), so the caller starts a fresh one
//! from the full history.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::task::AbortHandle;
use xxhash_rust::xxh64::Xxh64;

use super::{ChatMessage, ChatRequest, LlmEvent};

/// An open conversation costs a CLI process or a server session, so few are kept, briefly.
const IDLE: Duration = Duration::from_secs(5 * 60);
const MAX_OPEN: usize = 4;

struct Slot<T> {
    item: T,
    order: u64,
    expiry: AbortHandle,
}

struct Slots<T> {
    open: HashMap<String, Slot<T>>,
    next: u64,
}

/// Idle conversations by session id. An item is taken out while in use and dropped (which closes
/// it) when it expires or is displaced.
pub(crate) struct Pool<T> {
    slots: Arc<Mutex<Slots<T>>>,
    idle: Duration,
}

impl<T> Clone for Pool<T> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            idle: self.idle,
        }
    }
}

impl<T: Send + 'static> Default for Pool<T> {
    fn default() -> Self {
        Self::with_idle(IDLE)
    }
}

fn lock<T>(slots: &Mutex<Slots<T>>) -> MutexGuard<'_, Slots<T>> {
    slots.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T: Send + 'static> Pool<T> {
    fn with_idle(idle: Duration) -> Self {
        Self {
            slots: Arc::new(Mutex::new(Slots {
                open: HashMap::new(),
                next: 0,
            })),
            idle,
        }
    }

    pub(crate) fn take(&self, key: &str) -> Option<T> {
        let slot = lock(&self.slots).open.remove(key)?;
        slot.expiry.abort();
        Some(slot.item)
    }

    /// Close every idle conversation.
    pub(crate) fn clear(&self) {
        let open = std::mem::take(&mut lock(&self.slots).open);
        for slot in open.values() {
            slot.expiry.abort();
        }
    }

    pub(crate) fn put(&self, key: &str, item: T) {
        let mut slots = lock(&self.slots);
        let order = slots.next;
        slots.next += 1;
        let expiry = {
            let (weak, key, idle) = (Arc::downgrade(&self.slots), key.to_owned(), self.idle);
            tokio::spawn(async move {
                tokio::time::sleep(idle).await;
                expire(&weak, &key, order);
            })
            .abort_handle()
        };
        let old = slots.open.insert(
            key.to_owned(),
            Slot {
                item,
                order,
                expiry,
            },
        );
        let oldest = (slots.open.len() > MAX_OPEN)
            .then(|| slots.open.iter().min_by_key(|(_, s)| s.order))
            .flatten()
            .map(|(k, _)| k.clone());
        let displaced = oldest.and_then(|k| slots.open.remove(&k));
        drop(slots);
        // Closing happens outside the lock.
        for slot in [old, displaced].into_iter().flatten() {
            slot.expiry.abort();
        }
    }
}

fn expire<T>(slots: &Weak<Mutex<Slots<T>>>, key: &str, order: u64) {
    let Some(slots) = slots.upgrade() else { return };
    let mut slots = lock(&slots);
    let expired = match slots.open.get(key) {
        Some(s) if s.order == order => slots.open.remove(key),
        _ => None,
    };
    drop(slots);
    drop(expired);
}

/// What an open conversation has seen: the last request and the reply to it.
pub(crate) struct Seen {
    count: usize,
    hash: u64,
    reply: String,
    pub(crate) calls: Vec<String>,
}

impl Seen {
    pub(crate) fn new(command: &str, req: &ChatRequest) -> Self {
        Self {
            count: req.messages.len(),
            hash: fingerprint(command, req, req.messages.len()),
            reply: String::new(),
            calls: Vec::new(),
        }
    }

    pub(crate) fn note(&mut self, ev: &LlmEvent) {
        match ev {
            LlmEvent::TextDelta(t) => self.reply.push_str(t),
            LlmEvent::ToolCallDelta { id: Some(id), .. } => self.calls.push(id.clone()),
            _ => {}
        }
    }

    /// The messages added since, when `req` continues this conversation.
    pub(crate) fn new_messages<'a>(
        &self,
        command: &str,
        req: &'a ChatRequest,
    ) -> Option<&'a [ChatMessage]> {
        let reply = req.messages.get(self.count)?;
        let added = &req.messages[self.count + 1..];
        let calls = reply.tool_calls.iter().flatten().map(|c| &c.id);
        let same = !added.is_empty()
            && added.iter().all(|m| m.role == "user" || m.role == "tool")
            && reply.role == "assistant"
            && reply.content.as_deref().unwrap_or("").trim() == self.reply.trim()
            && calls.eq(self.calls.iter())
            && fingerprint(command, req, self.count) == self.hash;
        same.then_some(added)
    }
}

/// Everything that shapes a conversation up to message `count`.
fn fingerprint(command: &str, req: &ChatRequest, count: usize) -> u64 {
    let mut h = Xxh64::new(0);
    let mut add = |s: &str| {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    add(command);
    add(&req.model);
    add(&format!("{:?} {:?}", req.reasoning_effort, req.max_tokens));
    for t in req.tools.iter() {
        add(&t.name);
        add(&t.description);
        add(&t.parameters.to_string());
    }
    for m in &req.messages[..count] {
        add(m.role);
        add(m.content.as_deref().unwrap_or(""));
        for c in m.tool_calls.iter().flatten() {
            add(&c.id);
            add(&c.function.name);
            add(&c.function.arguments);
        }
        add(m.tool_call_id.as_deref().unwrap_or(""));
        for media in m.media.iter() {
            add(&media.mime);
            add(&media.data);
        }
    }
    h.digest()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{FunctionCall, ToolCallMsg};

    fn call(id: &str) -> ToolCallMsg {
        ToolCallMsg {
            id: id.into(),
            kind: "function",
            function: FunctionCall {
                name: "bash".into(),
                arguments: "{}".into(),
            },
        }
    }

    fn seen(req: &ChatRequest) -> Seen {
        let mut s = Seen::new("cli", req);
        s.note(&LlmEvent::TextDelta("on ".into()));
        s.note(&LlmEvent::TextDelta("it".into()));
        s.note(&LlmEvent::ToolCallDelta {
            index: 0,
            id: Some("c1".into()),
            name: Some("bash".into()),
            arguments: None,
        });
        s
    }

    #[test]
    fn only_an_exact_continuation_is_reused() {
        let first = vec![ChatMessage::system("sys"), ChatMessage::user("go")];
        let s = seen(&ChatRequest::new("m", first.clone()));
        let next = |edit: &dyn Fn(&mut ChatRequest)| {
            let mut messages = first.clone();
            messages.push(ChatMessage::assistant_tool_calls(
                Some("on it".into()),
                vec![call("c1")],
            ));
            messages.push(ChatMessage::tool_result("c1", "out"));
            let mut req = ChatRequest::new("m", messages);
            edit(&mut req);
            s.new_messages("cli", &req).map(<[_]>::len)
        };
        assert_eq!(next(&|_| {}), Some(1));
        assert_eq!(
            next(&|r| r.messages.push(ChatMessage::user("and"))),
            Some(2)
        );

        assert_eq!(next(&|r| r.model = "other".into()), None);
        assert_eq!(next(&|r| r.max_tokens = Some(1)), None);
        assert_eq!(next(&|r| r.messages[0] = ChatMessage::system("new")), None);
        assert_eq!(next(&|r| r.messages[1] = ChatMessage::user("edited")), None);
        assert_eq!(next(&|r| r.messages[2].tool_calls = None), None);
        assert_eq!(next(&|r| r.messages[2].content = Some("x".into())), None);
        assert_eq!(next(&|r| r.messages.truncate(3)), None);
        assert_eq!(next(&|r| r.messages.truncate(1)), None);
        assert_eq!(
            next(&|r| r.messages.push(ChatMessage::assistant("later"))),
            None
        );
    }

    #[tokio::test]
    async fn idle_and_displaced_conversations_are_closed() {
        let pool = Pool::with_idle(Duration::from_millis(80));
        let item = Arc::new(());
        for i in 0..=MAX_OPEN {
            pool.put(&i.to_string(), item.clone());
        }
        assert_eq!(Arc::strong_count(&item), 1 + MAX_OPEN);
        assert!(pool.take("0").is_none(), "the oldest makes room");
        let kept = pool.take("1").unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(pool.take("2").is_none());
        drop(kept);
        assert_eq!(Arc::strong_count(&item), 1);
        pool.put("3", item.clone());
        pool.clear();
        assert_eq!(Arc::strong_count(&item), 1);
    }
}
