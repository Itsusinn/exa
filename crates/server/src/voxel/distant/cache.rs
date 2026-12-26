use std::collections::{BTreeMap, BTreeSet};

pub(super) trait Payload {
    fn bytes(&self) -> usize;
}

struct Entry<V> {
    used: u64,
    value: V,
}

/// Only insertion and explicit touches advance recency. Probes and
/// invalidations must leave the eviction order intact.
pub(super) struct Cache<K, V, const ENTRIES: usize, const BYTES: usize> {
    entries: BTreeMap<K, Entry<V>>,
    lru: BTreeSet<(u64, K)>,
    clock: u64,
    bytes: usize,
}

impl<K, V, const ENTRIES: usize, const BYTES: usize> Default for Cache<K, V, ENTRIES, BYTES> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            lru: BTreeSet::new(),
            clock: 0,
            bytes: 0,
        }
    }
}

impl<K: Copy + Ord, V: Payload, const ENTRIES: usize, const BYTES: usize>
    Cache<K, V, ENTRIES, BYTES>
{
    pub(super) fn peek(&self, key: K) -> Option<&V> {
        self.entries.get(&key).map(|entry| &entry.value)
    }

    pub(super) fn touch(&mut self, key: K) {
        if let Some(entry) = self.entries.get_mut(&key) {
            self.lru.remove(&(entry.used, key));
            self.clock += 1;
            entry.used = self.clock;
            self.lru.insert((entry.used, key));
        }
    }

    pub(super) fn insert(&mut self, key: K, value: V) {
        self.clock += 1;
        let used = self.clock;
        let bytes = value.bytes();
        if let Some(old) = self.entries.insert(key, Entry { used, value }) {
            self.untrack(key, old);
        }
        self.lru.insert((used, key));
        self.bytes += bytes;
        self.trim();
    }

    pub(super) fn update(&mut self, key: K, edit: impl FnOnce(&mut V)) {
        if let Some(entry) = self.entries.get_mut(&key) {
            let before = entry.value.bytes();
            edit(&mut entry.value);
            self.bytes = self.bytes - before + entry.value.bytes();
            self.trim();
        }
    }

    pub(super) fn remove(&mut self, key: K) {
        if let Some(old) = self.entries.remove(&key) {
            self.untrack(key, old);
        }
    }

    fn untrack(&mut self, key: K, old: Entry<V>) {
        self.lru.remove(&(old.used, key));
        self.bytes -= old.value.bytes();
    }

    pub(super) fn least_recent(&self) -> Option<K> {
        self.lru.first().map(|&(_, key)| key)
    }

    fn trim(&mut self) {
        while self.entries.len() > ENTRIES || self.bytes > BYTES {
            let key = self
                .least_recent()
                .expect("missing cache eviction candidate");
            self.remove(key);
        }
    }

    #[cfg(test)]
    pub(super) fn occupancy(&self) -> [usize; 2] {
        assert_eq!(self.entries.len(), self.lru.len());
        assert!(self.entries.len() <= ENTRIES && self.bytes <= BYTES);
        [self.entries.len(), self.bytes]
    }

    #[cfg(test)]
    pub(super) fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.values().map(|entry| &entry.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Size(usize);

    impl Payload for Size {
        fn bytes(&self) -> usize {
            self.0
        }
    }

    type TinyCache = Cache<u8, Size, 3, 8>;

    fn check(cache: &TinyCache, expected: &[(u8, usize)]) {
        let bytes = expected.iter().map(|(_, size)| size).sum();
        assert_eq!(cache.occupancy(), [expected.len(), bytes]);
        for (&(used, key), &(want_key, want_size)) in cache.lru.iter().zip(expected) {
            assert_eq!(key, want_key);
            assert_eq!(cache.entries[&key].used, used);
            assert_eq!(cache.peek(key).unwrap().bytes(), want_size);
        }
    }

    #[test]
    fn repeated_hits_and_replacements_promote_only_the_used_key() {
        let mut cache = TinyCache::default();
        cache.insert(3, Size(2));
        cache.insert(1, Size(1));
        cache.insert(2, Size(2));
        cache.touch(3);
        cache.touch(3);
        cache.touch(9);
        check(&cache, &[(1, 1), (2, 2), (3, 2)]);
        cache.insert(4, Size(1));
        check(&cache, &[(2, 2), (3, 2), (4, 1)]);
        cache.insert(2, Size(5));
        check(&cache, &[(3, 2), (4, 1), (2, 5)]);
        cache.insert(2, Size(1));
        check(&cache, &[(3, 2), (4, 1), (2, 1)]);
        cache.remove(4);
        cache.remove(4);
        cache.update(4, |_| panic!("missing entry updated"));
        check(&cache, &[(3, 2), (2, 1)]);
    }

    #[test]
    fn updates_preserve_order_and_evict_until_the_byte_budget_is_met() {
        let mut cache = TinyCache::default();
        cache.insert(3, Size(4));
        cache.insert(1, Size(3));
        cache.update(3, |size| size.0 = 2);
        cache.insert(2, Size(3));
        check(&cache, &[(3, 2), (1, 3), (2, 3)]);
        cache.update(2, |size| size.0 = 6);
        check(&cache, &[(2, 6)]);
        cache.insert(1, Size(2));
        cache.update(2, |size| size.0 = 7);
        check(&cache, &[(1, 2)]);
        cache.insert(1, Size(9));
        check(&cache, &[]);
    }
}
