//! An in-memory directory for tests, which also counts its calls.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use thoth_errors::{ThothError, ThothResult};

use super::directory::{
    AuthorizationFilter, DirectoryFuture, IdentityDirectory, RawAuthorization, RawUser,
};

#[derive(Default)]
pub(crate) struct FakeDirectory {
    pub grants: Mutex<Vec<RawAuthorization>>,
    pub users: Mutex<Vec<RawUser>>,
    pub fail: Mutex<bool>,
    pub calls: AtomicUsize,
}

impl FakeDirectory {
    pub fn with(grants: Vec<RawAuthorization>, users: Vec<RawUser>) -> Self {
        FakeDirectory {
            grants: Mutex::new(grants),
            users: Mutex::new(users),
            ..Default::default()
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn set_failing(&self, fail: bool) {
        *self.fail.lock().unwrap() = fail;
    }
}

impl IdentityDirectory for FakeDirectory {
    fn list_authorizations<'a>(
        &'a self,
        filter: &'a AuthorizationFilter,
    ) -> DirectoryFuture<'a, Vec<RawAuthorization>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let result: ThothResult<Vec<RawAuthorization>> = if *self.fail.lock().unwrap() {
            Err(ThothError::InternalError("fake failure".to_string()))
        } else {
            Ok(self
                .grants
                .lock()
                .unwrap()
                .iter()
                .filter(|grant| match filter {
                    AuthorizationFilter::Organisation(org) => &grant.org_id == org,
                    AuthorizationFilter::User(user) => &grant.user_id == user,
                })
                .cloned()
                .collect())
        };
        Box::pin(async move { result })
    }

    fn list_users<'a>(&'a self, user_ids: &'a [String]) -> DirectoryFuture<'a, Vec<RawUser>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let result: ThothResult<Vec<RawUser>> = if *self.fail.lock().unwrap() {
            Err(ThothError::InternalError("fake failure".to_string()))
        } else {
            Ok(self
                .users
                .lock()
                .unwrap()
                .iter()
                .filter(|user| user_ids.contains(&user.user_id))
                .cloned()
                .collect())
        };
        Box::pin(async move { result })
    }
}
