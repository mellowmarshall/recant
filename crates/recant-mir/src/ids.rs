//! The hash of R-MIR's id keys ([`Value`](crate::ir::Value) and
//! [`Label`](crate::ir::Label), each one `u32`) for the maps on the
//! interpreter's hot path: the live values of an activation and the block
//! each label lands on (#282). The standard hasher (SipHash) is built to
//! resist chosen keys; these keys come from a checked module, so one
//! multiplication by an odd constant is enough. It changes no map's
//! contents, only where the map keeps each entry.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// 2^64 divided by the golden ratio, rounded to odd: its product with a
/// key spreads the key's bits into the high bits, which the map's tag
/// reads, and keeps the low bits a bijection of the key's low bits.
const SPREAD: u64 = 0x9e37_79b9_7f4a_7c15;

/// The hasher: each word written is mixed in with one multiplication.
#[derive(Clone, Copy, Debug, Default)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(SPREAD);
    }
}

/// A map keyed by ids, hashed by [`IdHasher`].
pub type IdMap<K, V> = HashMap<K, V, BuildHasherDefault<IdHasher>>;
