//! End-to-end encryption between a paired phone and `wotd`, for use over a transport that is not
//! trusted (a tunnel or proxy that terminates TLS). Transport-agnostic: bytes in, bytes out.
//!
//! `Noise_IK_25519_ChaChaPoly_SHA256`: the phone knows the daemon's public key from the pairing
//! link, and its own long-lived key *is* its login, so nothing reusable is ever sent. One WebSocket
//! binary message carries one Noise message:
//!
//! 1. phone → daemon: handshake, payload [`ClientHello`]
//! 2. daemon → phone: handshake, empty payload
//! 3. both ways: records of `[flag][part of a JSON message]`; flag 1 marks the last part.
//!
//! Records are numbered, so a dropped, repeated or reordered one fails to decrypt.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use snow::{Builder, HandshakeState, StatelessTransportState};

const PATTERN: &str = "Noise_IK_25519_ChaChaPoly_SHA256";
const PROLOGUE: &[u8] = b"wot-remote/1";
/// Largest Noise message, so also the largest WebSocket message either side sends.
pub const MAX_RECORD: usize = 65_535;
const TAG: usize = 16;
const MAX_PART: usize = MAX_RECORD - TAG - 1;
const MORE: u8 = 0;
const LAST: u8 = 1;

pub const KEY_LEN: usize = 32;
pub type Key = [u8; KEY_LEN];

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("encryption failed: {0}")]
    Noise(#[from] snow::Error),
    #[error("malformed message")]
    Malformed,
    #[error("message too large")]
    TooLarge,
    #[error("not a pairing link")]
    BadLink,
}

type Result<T> = std::result::Result<T, RemoteError>;

/// A long-lived X25519 key pair.
#[derive(Clone)]
pub struct KeyPair {
    pub private: Key,
    pub public: Key,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeyPair({})", encode_key(&self.public))
    }
}

fn builder<'a>() -> Result<Builder<'a>> {
    let params = PATTERN.parse().map_err(RemoteError::Noise)?;
    Ok(Builder::new(params).prologue(PROLOGUE)?)
}

impl KeyPair {
    pub fn generate() -> Result<Self> {
        let k = builder()?.generate_keypair()?;
        Ok(Self {
            private: k.private.try_into().map_err(|_| RemoteError::Malformed)?,
            public: k.public.try_into().map_err(|_| RemoteError::Malformed)?,
        })
    }
}

pub fn encode_key(key: &Key) -> String {
    B64.encode(key)
}

pub fn decode_key(s: &str) -> Option<Key> {
    B64.decode(s).ok()?.try_into().ok()
}

/// What the phone says about itself, encrypted to the daemon's key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientHello {
    /// Shown in `wot devices list`.
    #[serde(default)]
    pub name: String,
    /// The one-time code from the pairing link; only needed the first time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// The phone's side of the handshake.
pub struct Initiator(HandshakeState);

impl Initiator {
    /// Returns the first message to send.
    pub fn start(me: &KeyPair, daemon: &Key, hello: &ClientHello) -> Result<(Self, Vec<u8>)> {
        let mut hs = builder()?
            .local_private_key(&me.private)?
            .remote_public_key(daemon)?
            .build_initiator()?;
        let payload = serde_json::to_vec(hello).map_err(|_| RemoteError::Malformed)?;
        let mut buf = vec![0; MAX_RECORD];
        let n = hs.write_message(&payload, &mut buf)?;
        buf.truncate(n);
        Ok((Self(hs), buf))
    }

    /// Takes the daemon's answer; fails unless it came from the holder of the daemon's key.
    pub fn finish(mut self, answer: &[u8]) -> Result<(Sealer, Opener)> {
        self.0.read_message(answer, &mut vec![0; MAX_RECORD])?;
        split(self.0)
    }
}

/// The daemon's side: who is calling, before anything has been answered.
pub struct Responder {
    hs: HandshakeState,
    /// The caller's public key. Holding its private half is proven by the first record that opens,
    /// not yet by this message (which could be a recording).
    pub device: Key,
    pub hello: ClientHello,
}

impl Responder {
    pub fn read(me: &KeyPair, first: &[u8]) -> Result<Self> {
        let mut hs = builder()?
            .local_private_key(&me.private)?
            .build_responder()?;
        let mut buf = vec![0; MAX_RECORD];
        let n = hs.read_message(first, &mut buf)?;
        let hello = serde_json::from_slice(&buf[..n]).map_err(|_| RemoteError::Malformed)?;
        let device = hs
            .get_remote_static()
            .and_then(|k| k.try_into().ok())
            .ok_or(RemoteError::Malformed)?;
        Ok(Self { hs, device, hello })
    }

    /// Returns the answer to send.
    pub fn accept(mut self) -> Result<(Vec<u8>, Sealer, Opener)> {
        let mut buf = vec![0; 256];
        let n = self.hs.write_message(&[], &mut buf)?;
        buf.truncate(n);
        let (s, o) = split(self.hs)?;
        Ok((buf, s, o))
    }
}

fn split(hs: HandshakeState) -> Result<(Sealer, Opener)> {
    let state = Arc::new(hs.into_stateless_transport_mode()?);
    Ok((
        Sealer {
            state: state.clone(),
            next: 0,
        },
        Opener {
            state,
            next: 0,
            partial: Vec::new(),
        },
    ))
}

/// Encrypts outgoing messages. Records must be sent in the order they are produced.
pub struct Sealer {
    state: Arc<StatelessTransportState>,
    next: u64,
}

impl Sealer {
    /// The records for one message, made one at a time so a large snapshot is never held twice.
    pub fn seal<'a>(&'a mut self, message: &'a [u8]) -> impl Iterator<Item = Result<Vec<u8>>> + 'a {
        let count = message.len().div_ceil(MAX_PART).max(1);
        (0..count).map(move |i| {
            let part = &message[i * MAX_PART..message.len().min((i + 1) * MAX_PART)];
            let mut plain = Vec::with_capacity(part.len() + 1);
            plain.push(if i + 1 == count { LAST } else { MORE });
            plain.extend_from_slice(part);
            let mut out = vec![0; plain.len() + TAG];
            let n = self.state.write_message(self.next, &plain, &mut out)?;
            self.next += 1;
            out.truncate(n);
            Ok(out)
        })
    }
}

/// Decrypts incoming records and puts messages back together.
pub struct Opener {
    state: Arc<StatelessTransportState>,
    next: u64,
    partial: Vec<u8>,
}

impl Opener {
    /// `Some` once a whole message has arrived. Any error is final: close the connection.
    pub fn open(&mut self, record: &[u8], max_message: usize) -> Result<Option<Vec<u8>>> {
        if record.len() > MAX_RECORD {
            return Err(RemoteError::TooLarge);
        }
        let mut plain = vec![0; record.len()];
        let n = self.state.read_message(self.next, record, &mut plain)?;
        self.next += 1;
        let (flag, part) = plain[..n].split_first().ok_or(RemoteError::Malformed)?;
        if self.partial.len() + part.len() > max_message {
            return Err(RemoteError::TooLarge);
        }
        self.partial.extend_from_slice(part);
        match *flag {
            LAST => Ok(Some(std::mem::take(&mut self.partial))),
            MORE => Ok(None),
            _ => Err(RemoteError::Malformed),
        }
    }
}

/// Everything a phone needs to pair: `wot://pair?k=<daemon key>&c=<one-time code>&u=<address>`.
/// Shown as a QR code. The address comes last and is taken verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingLink {
    pub url: String,
    pub daemon: Key,
    pub code: String,
}

const LINK: &str = "wot://pair?k=";

impl std::fmt::Display for PairingLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = encode_key(&self.daemon);
        write!(f, "{LINK}{key}&c={}&u={}", self.code, self.url)
    }
}

impl std::str::FromStr for PairingLink {
    type Err = RemoteError;

    fn from_str(s: &str) -> Result<Self> {
        let parse = || {
            let (key, rest) = s.trim().strip_prefix(LINK)?.split_once("&c=")?;
            let (code, url) = rest.split_once("&u=")?;
            (!code.is_empty() && !url.is_empty()).then_some(())?;
            Some(Self {
                url: url.to_owned(),
                daemon: decode_key(key)?,
                code: code.to_owned(),
            })
        };
        parse().ok_or(RemoteError::BadLink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 4 * 1024 * 1024;

    type Side = (Sealer, Opener);

    fn connected() -> (Side, Side) {
        let (phone, daemon) = (KeyPair::generate().unwrap(), KeyPair::generate().unwrap());
        let hello = ClientHello {
            name: "phone".into(),
            code: Some("c0de".into()),
        };
        let (init, first) = Initiator::start(&phone, &daemon.public, &hello).unwrap();
        assert!(!first.windows(4).any(|w| w == b"c0de"), "code is encrypted");
        let r = Responder::read(&daemon, &first).unwrap();
        assert_eq!((r.device, &r.hello), (phone.public, &hello));
        let (answer, ds, d_o) = r.accept().unwrap();
        (init.finish(&answer).unwrap(), (ds, d_o))
    }

    fn deliver(from: &mut Sealer, to: &mut Opener, msg: &[u8]) -> (usize, Vec<u8>) {
        let mut out = None;
        let mut records = 0;
        for r in from.seal(msg) {
            assert!(out.is_none(), "message ended early");
            out = to.open(&r.unwrap(), MAX).unwrap();
            records += 1;
        }
        (records, out.expect("message is complete"))
    }

    #[test]
    fn messages_of_every_size_survive_both_ways() {
        let ((mut ps, mut po), (mut ds, mut d_o)) = connected();
        for (len, records) in [
            (0, 1),
            (1, 1),
            (MAX_PART, 1),
            (MAX_PART + 1, 2),
            (MAX, MAX.div_ceil(MAX_PART)),
        ] {
            let msg: Vec<u8> = (0..len).map(|i| i as u8).collect();
            assert_eq!(deliver(&mut ps, &mut d_o, &msg), (records, msg.clone()));
            assert_eq!(deliver(&mut ds, &mut po, &msg), (records, msg));
        }
    }

    #[test]
    fn tampered_repeated_reordered_and_oversized_records_are_refused() {
        let ((mut ps, _), (_, mut d_o)) = connected();
        let mut bad = ps.seal(b"hi").next().unwrap().unwrap();
        bad[0] ^= 1;
        assert!(d_o.open(&bad, MAX).is_err());

        let ((mut ps, _), (_, mut d_o)) = connected();
        let one = ps.seal(b"one").next().unwrap().unwrap();
        assert!(d_o.open(&one, MAX).unwrap().is_some());
        assert!(d_o.open(&one, MAX).is_err(), "repeat");

        let ((mut ps, _), (_, mut d_o)) = connected();
        let _first = ps.seal(b"one").next().unwrap().unwrap();
        let second = ps.seal(b"two").next().unwrap().unwrap();
        assert!(d_o.open(&second, MAX).is_err(), "gap");

        let ((mut ps, _), (_, mut d_o)) = connected();
        let r = ps.seal(&[0; 100]).next().unwrap().unwrap();
        assert!(matches!(d_o.open(&r, 99), Err(RemoteError::TooLarge)));
    }

    #[test]
    fn only_the_real_daemon_can_answer() {
        let (phone, daemon, fake) = (
            KeyPair::generate().unwrap(),
            KeyPair::generate().unwrap(),
            KeyPair::generate().unwrap(),
        );
        let (_, first) = Initiator::start(&phone, &daemon.public, &ClientHello::default()).unwrap();
        assert!(Responder::read(&fake, &first).is_err());
    }

    #[test]
    fn pairing_links_round_trip_and_junk_is_refused() {
        let link = PairingLink {
            url: "wss://wot.example.com/remote?x=1&u=2".into(),
            daemon: KeyPair::generate().unwrap().public,
            code: "abc123".into(),
        };
        assert_eq!(link.to_string().parse::<PairingLink>().unwrap(), link);
        for bad in ["", "https://x", "wot://pair?k=short&c=a&u=wss://x", LINK] {
            assert!(bad.parse::<PairingLink>().is_err(), "{bad}");
        }
    }
}
