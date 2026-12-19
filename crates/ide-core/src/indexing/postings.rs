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

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let slot = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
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

/// Slots (offsets in a block) as stored.
fn decode_set(bytes: &[u8]) -> BTreeSet<u16> {
    match bytes.split_first() {
        Some((&LIST, rest)) => rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect(),
        Some((&BITS, rest)) => {
            let mut out = BTreeSet::new();
            for (i, byte) in rest.iter().enumerate() {
                for bit in 0..8 {
                    if byte & (1 << bit) != 0 {
                        out.insert((i * 8 + bit) as u16);
                    }
                }
            }
            out
        }
        _ => BTreeSet::new(),
    }
}

fn encode_set(set: &BTreeSet<u16>) -> Vec<u8> {
    if set.len() <= LIST_MAX {
        let mut out = Vec::with_capacity(1 + set.len() * 2);
        out.push(LIST);
        for s in set {
            out.extend_from_slice(&s.to_be_bytes());
        }
        out
    } else {
        let mut out = vec![0u8; 1 + (BLOCK as usize) / 8];
        out[0] = BITS;
        for s in set {
            out[1 + usize::from(*s) / 8] |= 1 << (s % 8);
        }
        out
    }
}

/// Changes to apply to one postings family, gathered over a batch of
/// files and written in bounded store batches.
#[derive(Debug, Default)]
pub struct Changes {
    /// `(posting key) -> (slots to add, slots to remove)`.
    sets: BTreeMap<Vec<u8>, (BTreeSet<u16>, BTreeSet<u16>)>,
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
        let old_set: BTreeSet<&Vec<u8>> = old.iter().collect();
        let new_set: BTreeSet<&Vec<u8>> = new.iter().collect();
        for t in old_set.difference(&new_set) {
            let entry = self.sets.entry(posting_key(t, root, block)).or_default();
            entry.0.remove(&offset);
            entry.1.insert(offset);
        }
        for t in new_set.difference(&old_set) {
            let entry = self.sets.entry(posting_key(t, root, block)).or_default();
            entry.1.remove(&offset);
            entry.0.insert(offset);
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
        for (key, (add, remove)) in self.sets {
            let mut set = snap
                .as_ref()
                .and_then(|s| s.get(&key).ok().flatten())
                .map(|v| decode_set(&v))
                .unwrap_or_default();
            let before = set.len();
            for s in &remove {
                set.remove(s);
            }
            set.extend(add);
            if set.is_empty() {
                if before > 0 {
                    batch.delete(&key).map_err(|e| e.to_string())?;
                    ops += 1;
                }
            } else {
                batch
                    .put(&key, &encode_set(&set))
                    .map_err(|e| e.to_string())?;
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
                decode_set(&v)
                    .into_iter()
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
        for n in [0usize, 1, 5, 256, 257, 4000] {
            let set: BTreeSet<u16> = (0..n as u16).map(|i| i.wrapping_mul(7) % 4096).collect();
            assert_eq!(decode_set(&encode_set(&set)), set, "{n}");
        }
        assert_eq!(encode_set(&[1, 2].into()).len(), 5);
        assert_eq!(encode_set(&(0..300).collect()).len(), 513);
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
        assert!(removed.1.contains(&1) && removed.0.is_empty());
        let added = &c.sets[&posting_key(b"cde", &root, 1)];
        assert!(added.0.contains(&1));
        assert!(!c.sets.contains_key(&posting_key(b"bcd", &root, 1)));
    }
}
