//! The DEFLATE fixture inputs, shared by the DEFLATE tests.
//!
//! `tests/data/deflate/` holds real tool output used as oracle data:
//!
//! - `<input>.1.gz` and `<input>.9.gz`: `gzip -1 -n -c <input>` and `gzip -9
//!   -n -c <input>`, made with /usr/bin/gzip, GNU gzip 1.14.
//! - `short.txt.name.gz`: `gzip -9 -c short.txt` (no `-n`) with the file's
//!   mtime set to 2026-11-02 00:00:00 UTC, so the header carries FNAME
//!   "short.txt" and MTIME 1793577600.
//! - `rfc1951.txt.zlib` and `short.txt.zlib`: `zlib.compress(data, 9)` from
//!   Python's zlib module (zlib 1.3.1), run outside the repository.
//!
//! The inputs: `rfc1951.txt` (RFC 1951 as fetched from
//! <https://www.rfc-editor.org/rfc/rfc1951.txt>, 36944 bytes) and
//! `short.txt` (121 bytes) and `tiny.txt` (35 bytes, small enough that gzip
//! uses the fixed code) are committed; `zeros100k.bin` (100000 zero
//! bytes), `random64k.bin` ([`random64k`]) and `empty.bin` (no bytes) are
//! regenerated here, and only their `.gz` files are committed.

/// The fixture directory.
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/deflate");

/// A fixture file's bytes.
pub fn read(name: &str) -> Vec<u8> {
    std::fs::read(format!("{DIR}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// 65536 bytes from the Numerical Recipes LCG s ← 1664525·s + 1013904223
/// (mod 2^32), seed s = 1951, each byte the top 8 bits of the new s.
pub fn random64k() -> Vec<u8> {
    let mut s: u32 = 1951;
    (0..65536)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 24) as u8
        })
        .collect()
}

/// Every fixture input, by file name.
pub fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("rfc1951.txt", read("rfc1951.txt")),
        ("short.txt", read("short.txt")),
        ("tiny.txt", read("tiny.txt")),
        ("zeros100k.bin", vec![0; 100_000]),
        ("random64k.bin", random64k()),
        ("empty.bin", Vec::new()),
    ]
}
