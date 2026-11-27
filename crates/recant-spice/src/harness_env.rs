//! Environment overrides for the opt-in Gate 2 / Gate 3 / Law (b) SPICE
//! integration harnesses (#754, #774, #859).
//!
//! Keeping all six reads here gives `scripts/fleet/env_reads.py` and
//! `fleet-shape.json` a single library source of truth (PLAYBOOK §6).

use std::path::PathBuf;

fn parse_usize(raw: Option<String>, default: usize) -> usize {
    raw.and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// Gate 2 SPICE segment store (`RECANT_G2_STORE`, falling back to `default`).
pub fn g2_store(default: &str) -> PathBuf {
    std::env::var_os("RECANT_G2_STORE").map_or_else(|| PathBuf::from(default), PathBuf::from)
}

/// Gate 3 / parity SPICE segment store (`RECANT_G3_STORE`, falling back to `default`).
pub fn g3_store(default: &str) -> PathBuf {
    std::env::var_os("RECANT_G3_STORE").map_or_else(|| PathBuf::from(default), PathBuf::from)
}

/// Gate 3 closed-loop run length in cycles (`RECANT_G3_CYCLES`, falling back to `default`).
pub fn g3_cycles(default: usize) -> usize {
    parse_usize(std::env::var("RECANT_G3_CYCLES").ok(), default)
}

/// Law (b) parity smoke run length in cycles (`RECANT_PARITY_CYCLES`, falling back to `default`).
pub fn parity_cycles(default: usize) -> usize {
    parse_usize(std::env::var("RECANT_PARITY_CYCLES").ok(), default)
}

/// Whether to rewrite committed Gate 2 replay accumulators (`RECANT_G3_WRITE_ACCS`).
pub fn g3_write_accs() -> bool {
    std::env::var_os("RECANT_G3_WRITE_ACCS").is_some()
}

/// Whether to rewrite committed Gate 3b cached tables (`RECANT_G3B_WRITE`).
pub fn g3b_write() -> bool {
    std::env::var_os("RECANT_G3B_WRITE").is_some()
}
