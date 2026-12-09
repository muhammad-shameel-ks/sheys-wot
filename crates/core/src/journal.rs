//! The store plus a live broadcast of every committed event, so the daemon can
//! stream `Delta`s to subscribed clients.

use tokio::sync::broadcast;
use wot_protocol::{SessionEvent, SessionId};

use crate::store::{Appended, Result, Store};

#[derive(Debug, Clone)]
pub struct Committed {
    pub session: SessionId,
    pub seq: u64,
    pub event: SessionEvent,
}

pub struct Journal {
    store: Store,
    tx: broadcast::Sender<Committed>,
}

impl Journal {
    pub fn new(store: Store) -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self { store, tx }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Persist, then broadcast. Duplicates (same idempotency key) are not re-broadcast.
    pub fn append(
        &self,
        session: &SessionId,
        event: &SessionEvent,
        idempotency_key: Option<&str>,
    ) -> Result<Appended> {
        let appended = self.store.append(session, event, idempotency_key)?;
        if !appended.duplicate {
            // No receivers is fine.
            let _ = self.tx.send(Committed {
                session: session.clone(),
                seq: appended.seq,
                event: event.clone(),
            });
        }
        Ok(appended)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Committed> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::BotId;

    #[tokio::test]
    async fn broadcasts_after_commit_but_not_duplicates() {
        let j = Journal::new(Store::open_in_memory().unwrap());
        let id = j.store().create_session(&BotId("b".into()), None).unwrap();
        let mut rx = j.subscribe();
        j.append(&id, &SessionEvent::Resumed, Some("k")).unwrap();
        j.append(&id, &SessionEvent::Resumed, Some("k")).unwrap();
        let got = rx.recv().await.unwrap();
        assert_eq!(got.seq, 1);
        assert!(rx.try_recv().is_err());
    }
}
