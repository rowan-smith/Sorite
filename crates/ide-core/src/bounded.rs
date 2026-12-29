//! What a bounded store does when it is full, in one place (P4H-011).

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

/// Append `item`; the oldest go so that at most `max` are kept.
pub(crate) fn push<T>(list: &mut VecDeque<T>, max: usize, item: T) {
    while list.len() >= max.max(1) {
        list.pop_front();
    }
    list.push_back(item);
}

/// Keep `value` under `key`. For what is cheap to make again: a full map is
/// emptied first, so nothing needs an order of use.
pub(crate) fn insert<K: Eq + Hash, V>(map: &mut HashMap<K, V>, max: usize, key: K, value: V) {
    if map.len() >= max.max(1) && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_store_makes_room() {
        let mut list = VecDeque::new();
        let mut map = HashMap::new();
        for i in 0..100 {
            push(&mut list, 8, i);
            insert(&mut map, 8, i, i);
            assert!(list.len() <= 8 && map.len() <= 8);
            assert_eq!(list.back(), Some(&i));
            assert_eq!(map.get(&i), Some(&i));
        }
        assert_eq!(list.front(), Some(&92));

        // A key that is there takes no room: the rest stays.
        while map.len() < 8 {
            let next = 1_000 + map.len();
            insert(&mut map, 8, next, 0);
        }
        insert(&mut map, 8, 1_007, 1);
        assert_eq!((map.len(), map[&1_007]), (8, 1));

        push(&mut list, 0, 7);
        assert_eq!(list, [7]);
    }
}
