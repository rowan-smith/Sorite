//! Inverted indexes on the coordinator (P4-005): an indexer that declares
//! a postings family lists *terms* per file (trigrams for text, names for
//! symbols), and the coordinator keeps, per term, the set of files that
//! contain it, so a query reads a few keys instead of every file.
//!
//! - **Slots.** Each file of a root gets a dense number (its slot), kept in
//!   the file's forward entry and mapped back to its path, so posting sets
//!   are small bitsets or lists of 16-bit offsets per block of
//!   [`BLOCK`] files.
//! - **Forward entry**, in the indexer's own family under the file's
//!   outputs prefix: the slot and the file's sorted terms. It is what makes
//!   an update a difference (terms removed, terms added) and a deletion
//!   exact.
//! - **Idempotent writes.** Postings are written before forward entries and
//!   stamps. Setting and clearing a slot are idempotent, so a session
//!   killed between the writes repairs itself when the file is indexed
//!   again.
//!
//! Keys in the postings family: `[len][term][root id][block]` for a
//! posting set; `[0xFF]`-prefixed keys for slot counters and slot paths
//! (terms are at most [`MAX_TERM`] bytes, so the two never meet).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use ide_index_store::{Batch, FamilySpec, IndexStore, Snapshot};

/// Files per posting block.
pub const BLOCK: u32 = 4096;
/// Longest term.
pub const MAX_TERM: usize = 64;
/// A term every file of an overflowing index carries: such a file is a
/// candidate for every query (its terms were too many to list).
pub const ALL: &[u8] = b"\x01*";
/// Operations per store batch when applying postings (below the store's
/// limit of 200,000).
const OPS_PER_BATCH: usize = 50_000;

const LIST: u8 = 0;
const BITS: u8 = 1;
/// A block with more slots than this is stored as a bitset.
const LIST_MAX: usize = 256;

/// One file's forward entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Forward {
    pub slot: u32,
    pub terms: Vec<Vec<u8>>,
}

impl Forward {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.terms.iter().map(|t| t.len() + 1).sum::<usize>());
        out.extend_from_slice(&self.slot.to_be_bytes());
        for t in &self.terms {
            out.push(t.len() as u8);
            out.extend_from_slice(t);
        }
        out
    }

    /// The slot alone: a search asks for it for each file, and the terms
    /// are thousands.
    pub fn slot_of(bytes: &[u8]) -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let slot = Self::slot_of(bytes)?;
        let mut terms = Vec::new();
        let mut rest = &bytes[4..];
        while let Some((&len, tail)) = rest.split_first() {
            let len = usize::from(len);
            terms.push(tail.get(..len)?.to_vec());
            rest = &tail[len..];
        }
        Some(Self { slot, terms })
    }
}

pub fn posting_key(term: &[u8], root: &[u8; 8], block: u16) -> Vec<u8> {
    let mut k = Vec::with_capacity(term.len() + 11);
    k.push(term.len() as u8);
    k.extend_from_slice(term);
    k.extend_from_slice(root);
    k.extend_from_slice(&block.to_be_bytes());
    k
}

fn term_prefix(term: &[u8]) -> Vec<u8> {
    let mut k = Vec::with_capacity(term.len() + 1);
    k.push(term.len() as u8);
    k.extend_from_slice(term);
    k
}

fn counter_key(root: &[u8; 8]) -> Vec<u8> {
    let mut k = vec![0xFF, b'N'];
    k.extend_from_slice(root);
    k
}

pub fn slot_key(root: &[u8; 8], slot: u32) -> Vec<u8> {
    let mut k = vec![0xFF, b'S'];
    k.extend_from_slice(root);
    k.extend_from_slice(&slot.to_be_bytes());
    k
}

/// The slots (offsets in a block) that hold a term, one bit each. Building
/// an index changes one for every trigram of every folder, so this is a
/// plain array and allocates nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slots([u8; BLOCK as usize / 8]);

impl Slots {
    fn none() -> Self {
        Self([0; BLOCK as usize / 8])
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut out = Self::none();
        match bytes.split_first() {
            Some((&LIST, rest)) => {
                for c in rest.chunks_exact(2) {
                    out.set(u16::from_be_bytes([c[0], c[1]]), true);
                }
            }
            Some((&BITS, rest)) => {
                let len = rest.len().min(out.0.len());
                out.0[..len].copy_from_slice(&rest[..len]);
            }
            _ => {}
        }
        out
    }

    /// Past the end of a block nothing is stored.
    fn set(&mut self, slot: u16, on: bool) {
        if let Some(byte) = self.0.get_mut(usize::from(slot) / 8) {
            let bit = 1 << (slot % 8);
            *byte = if on { *byte | bit } else { *byte & !bit };
        }
    }

    fn len(&self) -> usize {
        self.0.iter().map(|b| b.count_ones() as usize).sum()
    }

    fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        (self.0.iter().enumerate())
            .filter(|(_, byte)| **byte != 0)
            .flat_map(|(i, byte)| {
                (0..8)
                    .filter(move |bit| byte & (1 << bit) != 0)
                    .map(move |bit| (i * 8 + bit) as u16)
            })
    }

    fn encode(&self) -> Vec<u8> {
        let len = self.len();
        if len <= LIST_MAX {
            let mut out = Vec::with_capacity(1 + len * 2);
            out.push(LIST);
            for s in self.iter() {
                out.extend_from_slice(&s.to_be_bytes());
            }
            out
        } else {
            let mut out = Vec::with_capacity(1 + self.0.len());
            out.push(BITS);
            out.extend_from_slice(&self.0);
            out
        }
    }
}

/// Changes to apply to one postings family, gathered over a batch of
/// files and written in bounded store batches.
#[derive(Debug, Default)]
pub struct Changes {
    /// Per posting key the slots to add (`true`) or remove, in order: the
    /// last word about a slot counts.
    sets: BTreeMap<Vec<u8>, Vec<(u16, bool)>>,
    /// Slot counters that moved, per root.
    counters: BTreeMap<[u8; 8], u32>,
    /// Slot paths to write (`Some`) or delete (`None`).
    slots: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.counters.is_empty() && self.slots.is_empty()
    }

    /// A slot for a new file of `root`.
    pub fn allocate(&mut self, snap: Option<&Snapshot>, root: &[u8; 8]) -> u32 {
        let next = match self.counters.get(root) {
            Some(n) => *n,
            None => snap
                .and_then(|s| s.get(&counter_key(root)).ok().flatten())
                .and_then(|v| v.get(..4).and_then(|b| b.try_into().ok()))
                .map_or(0, u32::from_be_bytes),
        };
        self.counters.insert(*root, next.saturating_add(1));
        next
    }

    /// A file's terms changed from `old` to `new` (sorted, deduplicated).
    pub fn update(
        &mut self,
        root: &[u8; 8],
        slot: u32,
        rel: Option<&str>,
        old: &[Vec<u8>],
        new: &[Vec<u8>],
    ) {
        let block = (slot / BLOCK) as u16;
        let offset = (slot % BLOCK) as u16;
        let mut change = |term: &[u8], on: bool| {
            let slots = self.sets.entry(posting_key(term, root, block));
            slots.or_default().push((offset, on));
        };
        // Both lists are sorted: walk them side by side.
        let (mut old, mut new) = (old.iter().peekable(), new.iter().peekable());
        loop {
            let order = match (old.peek(), new.peek()) {
                (Some(o), Some(n)) => o.cmp(n),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => break,
            };
            match order {
                Ordering::Less => change(old.next().expect("peeked"), false),
                Ordering::Greater => change(new.next().expect("peeked"), true),
                Ordering::Equal => {
                    old.next();
                    new.next();
                }
            }
        }
        let key = slot_key(root, slot);
        match rel {
            Some(rel) => {
                self.slots.insert(key, Some(rel.as_bytes().to_vec()));
            }
            None => {
                self.slots.insert(key, None);
            }
        }
    }

    /// Write everything, in batches of at most [`OPS_PER_BATCH`].
    pub fn apply(self, store: &IndexStore, family: &FamilySpec) -> Result<(), String> {
        let snap = store.read(family).ok();
        let mut batch = Batch::new();
        let mut ops = 0usize;
        let flush = |batch: &mut Batch, ops: &mut usize| -> Result<(), String> {
            if *ops > 0 {
                store.write(family, batch).map_err(|e| e.to_string())?;
                *batch = Batch::new();
                *ops = 0;
            }
            Ok(())
        };
        for (key, changes) in self.sets {
            let stored = snap.as_ref().and_then(|s| s.get(&key).ok().flatten());
            let mut slots = stored.as_deref().map_or_else(Slots::none, Slots::decode);
            for (slot, on) in changes {
                slots.set(slot, on);
            }
            let bytes = slots.encode();
            // `LIST` and nothing after it: no file is left.
            if bytes.len() == 1 {
                if stored.is_some() {
                    batch.delete(&key).map_err(|e| e.to_string())?;
                    ops += 1;
                }
            } else if stored.as_ref() != Some(&bytes) {
                batch.put(&key, &bytes).map_err(|e| e.to_string())?;
                ops += 1;
            }
            if ops >= OPS_PER_BATCH {
                flush(&mut batch, &mut ops)?;
            }
        }
        for (key, path) in self.slots {
            match path {
                Some(p) => batch.put(&key, &p),
                None => batch.delete(&key),
            }
            .map_err(|e| e.to_string())?;
            ops += 1;
            if ops >= OPS_PER_BATCH {
                flush(&mut batch, &mut ops)?;
            }
        }
        for (root, next) in self.counters {
            batch
                .put(&counter_key(&root), &next.to_be_bytes())
                .map_err(|e| e.to_string())?;
            ops += 1;
        }
        flush(&mut batch, &mut ops)
    }
}

/// The slots of `root` that hold `term`, or `None` when the term is in no
/// file of that root.
pub fn slots_with(snap: &Snapshot, term: &[u8], root: &[u8; 8]) -> BTreeSet<u32> {
    let mut prefix = term_prefix(term);
    prefix.extend_from_slice(root);
    let mut out = BTreeSet::new();
    if let Ok((entries, _)) = snap.prefix(&prefix, usize::MAX) {
        for (k, v) in entries {
            let Some(block) = k.get(prefix.len()..prefix.len() + 2) else {
                continue;
            };
            let block = u32::from(u16::from_be_bytes([block[0], block[1]]));
            out.extend(
                Slots::decode(&v)
                    .iter()
                    .map(|o| block * BLOCK + u32::from(o)),
            );
        }
    }
    out
}

/// The workspace-relative path of a slot.
pub fn slot_path(snap: &Snapshot, root: &[u8; 8], slot: u32) -> Option<String> {
    snap.get(&slot_key(root, slot))
        .ok()
        .flatten()
        .and_then(|v| String::from_utf8(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_round_trip_as_lists_and_bitsets() {
        let of = |slots: &mut dyn Iterator<Item = u16>| {
            let mut out = Slots::none();
            slots.for_each(|s| out.set(s, true));
            out
        };
        for n in [0usize, 1, 5, 256, 257, 4000, 4096] {
            let set: BTreeSet<u16> = (0..n as u16).map(|i| i.wrapping_mul(7) % 4096).collect();
            let slots = of(&mut set.iter().copied());
            assert_eq!(slots.len(), set.len());
            assert!(slots.iter().eq(set.iter().copied()), "{n}");
            assert_eq!(Slots::decode(&slots.encode()), slots, "{n}");
        }
        assert_eq!(of(&mut [1, 2].into_iter()).encode(), [0, 0, 1, 0, 2]);
        assert_eq!(of(&mut (0..300)).encode().len(), 513);
        // What does not belong in a block is left out.
        assert_eq!(Slots::decode(&[LIST, 0x10, 0]), Slots::none());
        assert_eq!(Slots::decode(&[9, 1, 1]), Slots::none());
    }

    #[test]
    fn forward_entries_round_trip() {
        let f = Forward {
            slot: 70_000,
            terms: vec![b"abc".to_vec(), b"".to_vec(), vec![0, 255, 7]],
        };
        assert_eq!(Forward::decode(&f.encode()), Some(f));
        assert_eq!(Forward::decode(b"\0\0"), None);
    }

    #[test]
    fn an_update_is_a_difference() {
        let root = [1u8; 8];
        let mut c = Changes::default();
        c.update(
            &root,
            4097,
            Some("a.txt"),
            &[b"abc".to_vec(), b"bcd".to_vec()],
            &[b"bcd".to_vec(), b"cde".to_vec()],
        );
        let removed = &c.sets[&posting_key(b"abc", &root, 1)];
        assert_eq!(*removed, [(1, false)]);
        let added = &c.sets[&posting_key(b"cde", &root, 1)];
        assert_eq!(*added, [(1, true)]);
        assert!(!c.sets.contains_key(&posting_key(b"bcd", &root, 1)));
    }
}
