//! Reviews live with the runner, not with a clone job that has already ended.

use crate::ssh::{
    Acceptance, AcceptedKey, HostKeyReport, HostKeyState, SshConfig, SshError, SshRemote,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, PoisonError},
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
    context: Context,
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
            context,
            key: AcceptedKey::new(&key.key_type, &key.fingerprint_sha256),
            state: report.state,
            used: false,
        };
        let mut reviews = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Accept checks the key against the latest report for this address.
        reviews.insert((report.host.clone(), report.port), review);
    }

    pub fn accept(
        &self,
        remote: &SshRemote,
        key: &AcceptedKey,
        accept: impl FnOnce(&Context, bool) -> Result<Acceptance, SshError>,
    ) -> Result<Acceptance, SshError> {
        // Keep the review stable through the recheck and append. Other clones
        // cannot replace it mid-acceptance and concurrent Accepts are serialized.
        let mut reviews = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let review = reviews
            .get_mut(&(remote.host.clone(), remote.port))
            .ok_or(SshError::ReviewStale)?;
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
        let result = accept(&review.context, !review.used);
        review.used |= result.is_ok();
        result
    }
}
