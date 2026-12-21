//! Version vectors for multi-master sync.
//!
//! Every replicating field carries a version vector: a map from device id to
//! the number of changes that device has made to the field. A local edit bumps
//! this device's entry; receiving a value from a peer merges theirs in with
//! per-device `max`, so a vector only ever grows. Comparing two vectors answers
//! the three cases a merge needs:
//!
//! - equal: the values are the same version,
//! - one dominates: it saw every change the other saw plus more, so it wins,
//! - concurrent: both sides changed independently, so the caller has to break
//!   the tie and keep the loser as a conflict instead of dropping it.
//!
//! The vector is stored as a JSON object in a text column so it survives in
//! SQLite untouched and stays readable when debugging a sync.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Version vector: device id → logical counter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VersionVector(pub BTreeMap<String, u64>);

/// How two version vectors relate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorOrder {
    /// Same contents.
    Equal,
    /// The first dominates: it contains every entry of the second, at least
    /// as high, and something higher.
    Dominates,
    /// The second dominates.
    Dominated,
    /// Neither dominates: each side has changes the other never saw.
    Concurrent,
}

impl VersionVector {
    /// Parse from the stored JSON. A malformed or empty value reads as empty,
    /// which treats the field as the oldest possible version.
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text.trim()).unwrap_or_default()
    }

    /// JSON form for storage.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_else(|_| "{}".to_string())
    }

    /// The counter for one device (0 when absent).
    pub fn get(&self, device: &str) -> u64 {
        self.0.get(device).copied().unwrap_or(0)
    }

    /// Record a local edit: this device's counter moves past everything it has
    /// seen from that device.
    pub fn bump(&mut self, device: &str) {
        let next = self.get(device) + 1;
        self.0.insert(device.to_string(), next);
    }

    /// Fold in another vector with per-device max (used when applying a peer's
    /// value: afterwards this side has seen everything the peer had seen).
    pub fn merge(&mut self, other: &VersionVector) {
        for (device, counter) in &other.0 {
            let entry = self.0.entry(device.clone()).or_insert(0);
            if *counter > *entry {
                *entry = *counter;
            }
        }
    }

    /// True when every entry of `other` is covered at the same or a higher
    /// counter.
    fn contains(&self, other: &VersionVector) -> bool {
        other
            .0
            .iter()
            .all(|(device, counter)| self.get(device) >= *counter)
    }

    /// How `self` relates to `other`.
    pub fn compare(&self, other: &VersionVector) -> VectorOrder {
        let self_contains = self.contains(other);
        let other_contains = other.contains(self);
        match (self_contains, other_contains) {
            (true, true) => VectorOrder::Equal,
            (true, false) => VectorOrder::Dominates,
            (false, true) => VectorOrder::Dominated,
            (false, false) => VectorOrder::Concurrent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bump_and_compare() {
        let mut a = VersionVector::default();
        a.bump("laptop");
        assert_eq!(a.get("laptop"), 1);

        let mut b = a.clone();
        b.bump("laptop");
        assert_eq!(a.compare(&b), VectorOrder::Dominated);
        assert_eq!(b.compare(&a), VectorOrder::Dominates);
        assert_eq!(a.compare(&a.clone()), VectorOrder::Equal);
    }

    #[test]
    fn concurrent_edits_do_not_dominate() {
        let mut a = VersionVector::default();
        a.bump("laptop");
        let mut b = VersionVector::default();
        b.bump("phone");
        assert_eq!(a.compare(&b), VectorOrder::Concurrent);
        assert_eq!(b.compare(&a), VectorOrder::Concurrent);
    }

    #[test]
    fn merge_keeps_both_sides() {
        let mut a = VersionVector::default();
        a.bump("laptop");
        let mut b = VersionVector::default();
        b.bump("phone");
        b.bump("phone");
        a.merge(&b);
        assert_eq!(a.get("laptop"), 1);
        assert_eq!(a.get("phone"), 2);
        assert_eq!(a.compare(&b), VectorOrder::Dominates);
    }

    #[test]
    fn json_round_trip_and_bad_input() {
        let mut v = VersionVector::default();
        v.bump("desk");
        let parsed = VersionVector::parse(&v.to_json());
        assert_eq!(parsed, v);
        assert_eq!(VersionVector::parse("not json"), VersionVector::default());
    }
}
