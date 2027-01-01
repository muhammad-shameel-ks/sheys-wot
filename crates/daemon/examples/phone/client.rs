//! A minimal phone: what the mobile app has to do to talk to `wotd` remotely.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wot_protocol::{ClientMessage, Op, PROTOCOL_VERSION, ReqId, ServerMessage};
use wot_remote::{ClientHello, Initiator, Key, KeyPair, Opener, Sealer};

pub type AnyError = Box<dyn std::error::Error + Send + Sync>;
pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Phone {
    pub ws: Socket,
    pub sealer: Sealer,
    pub opener: Opener,
}

impl Phone {
    /// Encrypted handshake, then the ordinary `Hello`. `code` only the first time.
    pub async fn connect(
        url: &str,
        daemon: &Key,
        me: &KeyPair,
        code: Option<String>,
    ) -> Result<Self, AnyError> {
        let hello = ClientHello {
            name: "test phone".into(),
            code,
        };
        let (init, first) = Initiator::start(me, daemon, &hello)?;
        let (mut ws, _) = connect_async(url).await?;
        ws.send(Message::Binary(first.into())).await?;
        let (sealer, opener) = init.finish(&binary(&mut ws).await?)?;
        let mut phone = Self { ws, sealer, opener };
        phone
            .request(Op::Hello {
                client: "phone".into(),
                protocol_version: PROTOCOL_VERSION,
                token: None,
                capabilities: vec![wot_protocol::CAP_SESSION_TITLE.to_owned()],
            })
            .await?;
        Ok(phone)
    }

    pub async fn send(&mut self, op: Op) -> Result<ReqId, AnyError> {
        let req_id = ReqId::new();
        let message = serde_json::to_vec(&ClientMessage {
            req_id: req_id.clone(),
            op,
        })?;
        for record in self.sealer.seal(&message) {
            self.ws.send(Message::Binary(record?.into())).await?;
        }
        Ok(req_id)
    }

    pub async fn recv(&mut self) -> Result<ServerMessage, AnyError> {
        loop {
            let record = binary(&mut self.ws).await?;
            if let Some(message) = self.opener.open(&record, usize::MAX)? {
                return Ok(serde_json::from_slice(&message)?);
            }
        }
    }

    /// Send `op` and return its reply (which may be an `Error`), skipping anything else.
    pub async fn request(&mut self, op: Op) -> Result<ServerMessage, AnyError> {
        let id = serde_json::to_value(self.send(op).await?)?;
        loop {
            let reply = self.recv().await?;
            if serde_json::to_value(&reply)?.get("req_id") == Some(&id) {
                return Ok(reply);
            }
        }
    }
}

pub async fn binary(ws: &mut Socket) -> Result<Vec<u8>, AnyError> {
    loop {
        match tokio::time::timeout(Duration::from_secs(60), ws.next()).await? {
            Some(Ok(Message::Binary(b))) => return Ok(b.to_vec()),
            Some(Ok(Message::Close(c))) => {
                let code = c.map_or(0, |c| u16::from(c.code));
                return Err(format!("the computer closed the connection ({code})").into());
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
            None => return Err("disconnected".into()),
        }
    }
}
