//! What a cipher here may be used for (#732, #1056): its provenance.
//!
//! [`CipherStatus::Vetted`] is a published, independently analysed
//! primitive run as its standard states it: RFC 8439 ChaCha20
//! ([`CHACHA20`]; `recant_workloads::chacha20`, the engine's
//! `kernels::chacha`, the register-resident R-MIR block of #1042).
//! [`CipherStatus::ResearchOnly`] is a design of this repository, made to
//! measure the hardware (constant rail load, no erasure, no memory): the
//! ARX-256 permutation of [`crate::arx256`]. Its only security evidence is
//! what this repository proves about it (bijectivity, and short-round
//! differential bounds); no one else has analysed it.
//!
//! Std only: recant-core-model's and recant-smt's tests include this file
//! with `crate::arx256` by `#[path]`.

/// The provenance of a cipher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CipherStatus {
    /// A published standard with independent cryptanalysis, run as the
    /// standard states it (its test vectors pass).
    Vetted,
    /// A design of this repository: NOT independently analysed. For
    /// energy and hardware research only; never for production security.
    ResearchOnly,
}

/// The warning every `research-only` cipher carries.
pub const RESEARCH_ONLY_WARNING: &str = "research-only: this cipher is a design of this repository \
and has NOT undergone independent cryptanalysis; it must not be used to protect real data or for \
production security";

impl CipherStatus {
    /// Its label in reports: `vetted` or `research-only`.
    pub fn label(self) -> &'static str {
        match self {
            CipherStatus::Vetted => "vetted",
            CipherStatus::ResearchOnly => "research-only",
        }
    }

    /// The warning a report prints beside the cipher's figures, if any.
    pub fn warning(self) -> Option<&'static str> {
        match self {
            CipherStatus::Vetted => None,
            CipherStatus::ResearchOnly => Some(RESEARCH_ONLY_WARNING),
        }
    }
}

/// RFC 8439 ChaCha20.
pub const CHACHA20: CipherStatus = CipherStatus::Vetted;
