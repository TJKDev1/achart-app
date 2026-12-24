//! What the broker asks of the plugin's store, and the answers that later updates bring.

use std::fmt;

use achart_sdk::host::{HostError, storage};

/// What the store says, or why it couldn't.
pub(crate) type Answered<T> = Result<T, HostError>;

/// An answer on its way.
pub(crate) struct Pending<T>(Box<dyn FnMut() -> Option<Answered<T>>>);

impl<T> Pending<T> {
    /// An answer that `take` gives once it is there, and only once.
    pub(crate) fn new(take: impl FnMut() -> Option<Answered<T>> + 'static) -> Self {
        Self(Box::new(take))
    }

    pub(crate) fn take(&mut self) -> Option<Answered<T>> {
        (self.0)()
    }
}

impl<T> fmt::Debug for Pending<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pending")
    }
}

/// The plugin's store. It does what it is asked in that order.
pub(crate) trait Store: fmt::Debug {
    /// Whether `name` is this node's own, which no other node has then.
    fn claim(&mut self, name: &str) -> Answered<Pending<bool>>;
    fn get(&mut self, key: &str) -> Answered<Pending<Option<Vec<u8>>>>;
    fn set(&mut self, key: &str, value: &[u8]) -> Answered<Pending<()>>;
    /// Deletes what is under `key`, some time. Whether it worked is never known.
    fn delete(&mut self, key: &str) -> Answered<()>;
    fn keys(&mut self) -> Answered<Pending<Vec<String>>>;
}

/// The one the host keeps for the plugin.
#[derive(Debug)]
pub(crate) struct HostStore;

impl Store for HostStore {
    // PIN: storage::claim(name) with 56cfc741.
    fn claim(&mut self, _name: &str) -> Answered<Pending<bool>> {
        Ok(Pending::new(|| Some(Ok(true))))
    }

    fn get(&mut self, key: &str) -> Answered<Pending<Option<Vec<u8>>>> {
        let mut token = storage::get(key)?;
        Ok(Pending::new(move || token.take()))
    }

    fn set(&mut self, key: &str, value: &[u8]) -> Answered<Pending<()>> {
        let mut token = storage::set(key, value)?;
        Ok(Pending::new(move || token.take()))
    }

    // It is done also if nothing waits for its answer.
    fn delete(&mut self, key: &str) -> Answered<()> {
        storage::delete(key).map(drop)
    }

    fn keys(&mut self) -> Answered<Pending<Vec<String>>> {
        let mut token = storage::keys()?;
        Ok(Pending::new(move || token.take()))
    }
}

#[cfg(test)]
pub(crate) mod fake;
