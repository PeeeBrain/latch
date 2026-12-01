use super::{storage::VaultStorage, AliasConfig, Entry, VaultData, SESSION_TIMEOUT_SECS};
use crate::crypto::aead;
use std::time::{Duration, SystemTime};
use tokio::sync::watch;
use zeroize::Zeroizing;

struct Session {
    key: Zeroizing<[u8; 32]>,
    last_activity: SystemTime,
}

pub struct Workspace {
    pub credentials: Vec<Entry>,
    pub alias_configs: Vec<AliasConfig>,
    pub default_provider_id: Option<String>,
    session: Option<Session>,
    session_generation: u64,
    alias_cancel: watch::Sender<bool>,
}

impl Workspace {
    pub fn new() -> Self {
        let (alias_cancel, _receiver) = watch::channel(false);
        Self {
            credentials: Vec::new(),
            alias_configs: Vec::new(),
            default_provider_id: None,
            session: None,
            session_generation: 0,
            alias_cancel,
        }
    }

    pub fn alias_cancel_receiver(&self) -> watch::Receiver<bool> {
        self.alias_cancel.subscribe()
    }

    pub fn is_unlocked(&self) -> bool {
        self.session.is_some()
    }

    pub fn last_activity(&self) -> Option<SystemTime> {
        self.session.as_ref().map(|session| session.last_activity)
    }

    pub fn check_session(&mut self) -> Result<(), String> {
        let generation = self.session_id().ok_or("Vault is locked")?;
        if self.expire_session(generation, SystemTime::now()) == Some(Duration::ZERO) {
            return Err("Session expired".to_string());
        }
        Ok(())
    }

    pub fn check_and_refresh(&mut self) -> Result<(), String> {
        self.check_session()?;
        self.refresh();
        Ok(())
    }

    pub fn session_id(&self) -> Option<u64> {
        self.is_unlocked().then_some(self.session_generation)
    }

    /// Return the next idle deadline, locking at expiry or on an invalid clock.
    /// An old host timer cannot affect a later unlock or auth rotation.
    pub fn expire_session(&mut self, generation: u64, now: SystemTime) -> Option<Duration> {
        if self.session_id() != Some(generation) {
            return None;
        }
        let remaining = self
            .last_activity()
            .and_then(|start| now.duration_since(start).ok())
            .and_then(|elapsed| Duration::from_secs(SESSION_TIMEOUT_SECS).checked_sub(elapsed))
            .unwrap_or(Duration::ZERO);
        if remaining.is_zero() {
            self.lock();
        }
        Some(remaining)
    }

    pub fn refresh(&mut self) {
        if let Some(session) = &mut self.session {
            session.last_activity = SystemTime::now();
        }
    }

    pub(crate) fn persist(&self, storage: &VaultStorage) -> Result<(), String> {
        let session = self.session.as_ref().ok_or("Vault is locked")?;
        let vault_data = VaultData::from_workspace(self);
        let json = Zeroizing::new(
            serde_json::to_string(&vault_data)
                .map_err(|e| format!("Failed to serialize: {}", e))?,
        );
        let encrypted = aead::encrypt(&session.key, &json)?;

        let mut vault = storage.read()?;
        vault.version = super::VAULT_VERSION.to_string();
        vault.data = encrypted;
        storage.write(&vault)
    }

    pub fn lock(&mut self) {
        // Dropping the Session zeroizes its key before clearing the Workspace.
        self.session = None;
        self.credentials.clear();
        self.alias_configs.clear();
        self.default_provider_id = None;
        self.alias_cancel.send_replace(true);
    }

    pub fn start(&mut self, key: [u8; 32]) {
        self.start_at(key, SystemTime::now());
    }

    pub(crate) fn start_at(&mut self, key: [u8; 32], last_activity: SystemTime) {
        self.session_generation = self.session_generation.wrapping_add(1);
        self.session = Some(Session {
            key: Zeroizing::new(key),
            last_activity,
        });
        self.alias_cancel.send_replace(false);
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshing_a_locked_workspace_cannot_create_a_session() {
        let mut workspace = Workspace::new();
        workspace.refresh();
        assert_eq!(workspace.last_activity(), None);
        assert_eq!(workspace.session_id(), None);

        workspace.start([1; 32]);
        workspace.lock();
        workspace.refresh();
        assert_eq!(workspace.last_activity(), None);
        assert_eq!(workspace.session_id(), None);
    }

    #[tokio::test]
    async fn locking_the_vault_cancels_pending_alias_requests() {
        let mut workspace = Workspace::new();
        workspace.start([1u8; 32]);
        let mut cancel = workspace.alias_cancel_receiver();

        workspace.lock();

        let cancelled = tokio::select! {
            _ = std::future::pending::<()>() => false,
            _ = cancel.changed() => true,
        };
        assert!(cancelled);
    }

    #[test]
    fn unlocking_the_vault_resets_alias_request_cancellation() {
        let mut workspace = Workspace::new();
        workspace.lock();
        workspace.start([2u8; 32]);

        let cancel = workspace.alias_cancel_receiver();

        assert!(!*cancel.borrow());
    }

    #[test]
    fn idle_deadline_follows_activity_and_ignores_previous_sessions() {
        let mut workspace = Workspace::new();
        workspace.start([1; 32]);
        workspace.credentials.push(Entry {
            id: "entry-1".to_string(),
            title: "Example".to_string(),
            username: "user".to_string(),
            password: "secret".to_string(),
            url: None,
            icon_url: None,
            totp_secret: None,
            alias_provider_id: None,
            fields: Vec::new(),
        });
        let first_session = workspace.session_id().unwrap();
        let start = workspace.last_activity().unwrap();
        workspace.session.as_mut().unwrap().last_activity = start + Duration::from_secs(60);

        assert_eq!(
            workspace.expire_session(first_session, start + Duration::from_secs(1800)),
            Some(Duration::from_secs(60))
        );
        assert!(workspace.is_unlocked());
        assert_eq!(
            workspace.expire_session(first_session, start + Duration::from_secs(1860)),
            Some(Duration::ZERO)
        );
        assert!(workspace.session.is_none());
        assert!(workspace.credentials.is_empty());

        workspace.start([2; 32]);
        assert_eq!(
            workspace.expire_session(first_session, start + Duration::from_secs(3600)),
            None
        );
        assert!(workspace.is_unlocked());
    }

    #[test]
    fn invalid_session_clock_clears_the_key() {
        let mut workspace = Workspace::new();
        workspace.start([1; 32]);
        let generation = workspace.session_id().unwrap();
        let before_activity = workspace.last_activity().unwrap() - Duration::from_secs(1);

        assert_eq!(
            workspace.expire_session(generation, before_activity),
            Some(Duration::ZERO)
        );
        assert!(!workspace.is_unlocked());
    }

    #[test]
    fn check_and_refresh_updates_session_activity() {
        let mut locked = Workspace::new();
        assert_eq!(locked.check_and_refresh().unwrap_err(), "Vault is locked");
        assert!(!locked.is_unlocked());

        let mut workspace = Workspace::new();
        workspace.start([1; 32]);
        let previous = SystemTime::now() - Duration::from_secs(1);
        workspace.session.as_mut().unwrap().last_activity = previous;

        workspace.check_and_refresh().unwrap();

        assert!(workspace.last_activity().unwrap() > previous);

        workspace.session.as_mut().unwrap().last_activity =
            SystemTime::now() - Duration::from_secs(SESSION_TIMEOUT_SECS + 1);
        assert_eq!(
            workspace.check_and_refresh().unwrap_err(),
            "Session expired"
        );
        assert!(!workspace.is_unlocked());
    }
}
