// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

pub(crate) struct KeyedPicks<K, P> {
    awaited: Vec<(K, usize)>,
    awaited_per_key: BTreeMap<K, usize>,
    picked: BTreeMap<K, BTreeMap<usize, P>>,
}

impl<K: Ord + Copy, P> KeyedPicks<K, P> {
    pub(crate) fn new(awaited: Vec<(K, usize)>) -> Self {
        let mut awaited_per_key = BTreeMap::new();
        for &(key, _) in &awaited {
            *awaited_per_key.entry(key).or_default() += 1;
        }
        Self {
            awaited,
            awaited_per_key,
            picked: BTreeMap::new(),
        }
    }

    pub(crate) fn take(&mut self, index: usize, pick: P) -> Option<(K, BTreeMap<usize, P>)> {
        let (key, part) = self.awaited[index];
        let picked = self.picked.entry(key).or_default();
        let _no_earlier_pick = picked.insert(part, pick);
        (picked.len() == self.awaited_per_key[&key]).then(|| (key, std::mem::take(picked)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_complete_once_the_last_of_its_awaited_parts_is_picked() {
        let (logical, firmware) = ("logical", "firmware");
        let mut picks = KeyedPicks::new(vec![(logical, 0), (logical, 2), (firmware, 1)]);

        assert!(picks.take(1, "logical part 2").is_none());
        assert_eq!(
            picks.take(2, "firmware part 1"),
            Some((firmware, BTreeMap::from([(1, "firmware part 1")])))
        );
        assert_eq!(
            picks.take(0, "logical part 0"),
            Some((
                logical,
                BTreeMap::from([(0, "logical part 0"), (2, "logical part 2")])
            ))
        );
    }
}
