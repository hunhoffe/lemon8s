//! A share of the gateway's connections for each address they come from, so that one host can't
//! hold them all before a key is ever checked.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use parking_lot::Mutex;

pub struct Sources {
    per_source: usize,
    open: Mutex<HashMap<IpAddr, usize>>,
}

/// One admitted connection; dropping it gives its source's share back.
pub struct Admitted {
    sources: Arc<Sources>,
    source: IpAddr,
}

impl Sources {
    pub fn new(per_source: usize) -> Arc<Self> {
        Arc::new(Self {
            per_source,
            open: Mutex::default(),
        })
    }

    /// Admits a connection from `source`, unless it already has its share open.
    pub fn admit(self: &Arc<Self>, source: IpAddr) -> Option<Admitted> {
        let mut open = self.open.lock();
        let count = open.entry(source).or_default();
        if *count >= self.per_source {
            return None;
        }
        *count += 1;
        Some(Admitted {
            sources: Arc::clone(self),
            source,
        })
    }
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let mut open = self.sources.open.lock();
        if let Some(count) = open.get_mut(&self.source) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_source_using_up_its_share_leaves_others_theirs() {
        let sources = Sources::new(2);
        let busy: IpAddr = "192.0.2.1".parse().unwrap();
        let other: IpAddr = "192.0.2.2".parse().unwrap();
        let first = sources.admit(busy).unwrap();
        let _second = sources.admit(busy).unwrap();
        assert!(sources.admit(busy).is_none());
        let _theirs = sources.admit(other).unwrap();
        drop(first);
        assert!(sources.admit(busy).is_some());
    }
}
