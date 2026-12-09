//! OAuth sign-in for remote MCP servers.
//!
//! The protocol work (metadata discovery, dynamic client registration, PKCE, token exchange and
//! refresh) is rmcp's. What is ours: tokens are kept in the vault under reserved names no wot can
//! read, list or reference, and the user completes the sign-in in their own browser.

use std::sync::Arc;

use async_trait::async_trait;
use rmcp::transport::auth::{
    AuthError, AuthorizationManager, AuthorizationRequest, AuthorizationSession, CredentialStore,
    StoredCredentials,
};

use crate::vault::{INTERNAL_PREFIX, SHARED, Vault};

/// Vault name for a server's OAuth credentials. Injective: `-` and `_` are encoded differently.
pub fn cred_name(server: &str) -> String {
    let mut s = String::from(INTERNAL_PREFIX);
    for c in server.chars() {
        match c {
            'a'..='z' => s.push(c.to_ascii_uppercase()),
            '0'..='9' => s.push(c),
            '_' => s.push_str("_U_"),
            _ => s.push_str("_D_"),
        }
    }
    s
}

/// Where a server's credentials live: shared for a global server, the wot's own otherwise.
pub fn cred_scope(global: bool, bot: &str) -> String {
    if global {
        SHARED.to_owned()
    } else {
        bot.to_owned()
    }
}

pub struct VaultStore {
    vault: Arc<Vault>,
    scope: String,
    name: String,
}

impl VaultStore {
    pub fn new(vault: Arc<Vault>, scope: String, server: &str) -> Self {
        Self {
            vault,
            scope,
            name: cred_name(server),
        }
    }
}

fn store_err(e: impl std::fmt::Display) -> AuthError {
    AuthError::CredentialStoreError(e.to_string())
}

#[async_trait]
impl CredentialStore for VaultStore {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        match self
            .vault
            .get_internal(&self.scope, &self.name)
            .map_err(store_err)?
        {
            Some(json) => serde_json::from_str(&json).map(Some).map_err(store_err),
            None => Ok(None),
        }
    }

    async fn save(&self, credentials: StoredCredentials) -> Result<(), AuthError> {
        let json = serde_json::to_string(&credentials).map_err(store_err)?;
        self.vault
            .set_internal(&self.scope, &self.name, &json, crate::memory::now_ms())
            .map_err(store_err)
    }

    async fn clear(&self) -> Result<(), AuthError> {
        self.vault
            .delete(&self.scope, &self.name)
            .map(|_| ())
            .map_err(store_err)
    }
}

/// Whether credentials exist for the server (without reading them out).
pub fn has_credentials(vault: &Vault, scope: &str, server: &str) -> bool {
    vault
        .get_internal(scope, &cred_name(server))
        .ok()
        .flatten()
        .is_some()
}

/// A manager wired to the vault, loaded with stored credentials if there are any.
/// `Ok(None)` = not signed in.
pub async fn signed_in_manager(
    vault: Arc<Vault>,
    scope: String,
    server: &str,
    url: &str,
) -> Result<Option<AuthorizationManager>, String> {
    let mut mgr = AuthorizationManager::new(url)
        .await
        .map_err(|e| format!("cannot reach the server's sign-in: {e}"))?;
    mgr.set_credential_store(VaultStore::new(vault, scope, server));
    match mgr.initialize_from_store().await {
        Ok(true) => Ok(Some(mgr)),
        Ok(false) => Ok(None),
        Err(e) => Err(format!("stored sign-in is unusable: {e}")),
    }
}

/// Start a sign-in: discover the server's authorization endpoints, register this client, and
/// return the session (holding the PKCE verifier) plus the link for the user to open.
pub async fn begin(
    vault: Arc<Vault>,
    scope: String,
    server: &str,
    url: &str,
    challenge: Option<&str>,
    redirect_uri: &str,
) -> Result<AuthorizationSession, String> {
    let mut mgr = AuthorizationManager::new(url)
        .await
        .map_err(|e| format!("cannot reach the server: {e}"))?;
    mgr.set_credential_store(VaultStore::new(vault, scope, server));
    let found = mgr
        .resolve_metadata_from_challenge(challenge.filter(|c| !c.is_empty()))
        .await
        .map_err(|e| format!("the server's sign-in could not be discovered: {e}"))?;
    mgr.set_metadata(found.metadata);
    let request = AuthorizationRequest::new(redirect_uri).with_client_name("sheys-wot");
    AuthorizationSession::new(mgr, request)
        .await
        .map_err(|(_, e)| format!("could not start sign-in: {e}"))
}

/// The `state` value inside an authorization URL (it identifies the pending sign-in).
pub fn state_of(auth_url: &str) -> Option<String> {
    reqwest::Url::parse(auth_url)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == "state")
        .map(|(_, v)| v.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_names_are_valid_vault_names_and_do_not_collide() {
        for s in ["github", "a-b", "a_b", "x9", "my-long_name-1"] {
            assert!(crate::vault::valid_name(&cred_name(s)), "{s}");
            assert!(crate::vault::is_internal(&cred_name(s)));
        }
        assert_ne!(cred_name("a-b"), cred_name("a_b"));
        assert_ne!(cred_name("ab"), cred_name("a-b"));
    }

    #[test]
    fn state_is_read_from_the_authorization_url() {
        assert_eq!(
            state_of("https://auth.example/authorize?client_id=x&state=abc123&code_challenge=y"),
            Some("abc123".into())
        );
        assert_eq!(state_of("https://auth.example/authorize"), None);
    }
}
