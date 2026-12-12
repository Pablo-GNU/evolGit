//! Reviews live with the runner, not with a clone job that has already ended.

use crate::ssh::{
    Acceptance, AcceptedKey, HostKeyReport, HostKeyState, PendingAcceptance, SshConfig, SshError,
    SshRemote,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

#[derive(Debug)]
pub(super) struct Context {
    pub parent: PathBuf,
    pub destination: PathBuf,
    pub remote: SshRemote,
    pub explicit_port: bool,
    pub config: SshConfig,
}

#[derive(Debug)]
struct Review {
    context: Arc<Context>,
    key: AcceptedKey,
    state: HostKeyState,
    used: bool,
}

#[derive(Debug, Default)]
pub(super) struct Reviews(Mutex<HashMap<(String, u16), Review>>);

impl Reviews {
    pub fn record(&self, report: &HostKeyReport, context: Context) {
        let Some(key) = report.keys.first() else {
            return;
        };
        let review = Review {
            context: Arc::new(context),
            key: AcceptedKey::new(&key.key_type, &key.fingerprint_sha256),
            state: report.state,
            used: false,
        };
        let mut reviews = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Accept checks the key against the latest report for this address.
        reviews.insert((report.host.clone(), report.port), review);
    }

    pub fn snapshot(
        &self,
        remote: &SshRemote,
        key: &AcceptedKey,
    ) -> Result<Option<(Arc<Context>, bool)>, SshError> {
        let reviews = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(review) = reviews.get(&(remote.host.clone(), remote.port)) else {
            return Ok(None);
        };
        if review.state == HostKeyState::Changed {
            return Err(SshError::ChangedKey {
                host: remote.host.clone(),
                port: remote.port,
                key_type: review.key.key_type.clone(),
            });
        }
        if *key != review.key {
            return Err(SshError::FingerprintMismatch {
                accepted: key.fingerprint_sha256.clone(),
                presented: vec![review.key.fingerprint_sha256.clone()],
            });
        }
        Ok(Some((Arc::clone(&review.context), review.used)))
    }

    pub fn finish(
        &self,
        remote: &SshRemote,
        context: &Arc<Context>,
        was_used: bool,
        pending: PendingAcceptance,
    ) -> Result<Acceptance, SshError> {
        let mut reviews = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let review = reviews
            .get_mut(&(remote.host.clone(), remote.port))
            .filter(|review| Arc::ptr_eq(&review.context, context))
            .ok_or(SshError::ReviewStale)?;
        // The same review was successfully accepted during our probes. Never
        // append twice; an acceptance started later must still check the store.
        if review.used && !was_used {
            return Ok(Acceptance::AlreadyKnown);
        }
        // This performs only the local append, serialized against record().
        let result = pending.finish()?;
        review.used = true;
        Ok(result)
    }
}
