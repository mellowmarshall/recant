//! Static beachhead workload catalog and symbol/reason helpers for the scorecard (#52).

use crate::scorecard_entry_aes::{
    Aes128Block, BASELINE_A_AES128_KEY, BASELINE_A_AES128_PLAINTEXT, FIPS_197_C1_CIPHERTEXT,
};
use crate::scorecard_entry_chacha::{
    BASELINE_A_CHACHA20_KEY, BASELINE_A_CHACHA20_NONCE, BASELINE_A_SUNSCREEN, Chacha20Blocks,
    RFC_8439_CIPHERTEXT, RFC_8439_KEYSTREAM,
};
use crate::scorecard_entry_pid::{
    BASELINE_A_PID_FINAL_INTEG, BASELINE_A_PID_OUTPUTS, PID_GAINS_Q16, PID_OUTPUT, PID_PLANT_SHIFT,
    PID_SETPOINTS, PidClosedLoop,
};
use crate::scorecard_entry_poly::{
    BASELINE_A_POLY1305_KEY, BASELINE_A_POLY1305_MSG, Poly1305Mac, RFC_8439_TAG,
};

/// How to look up a function or inherent method in the LLVM IR.
#[derive(Clone, Copy)]
pub(crate) enum EntryTarget {
    /// A plain Rust module path (e.g. `recant_workloads::sha256::compress`).
    Path(&'static str),
    /// An inherent method on a type (found in IR without hardcoding the
    /// crate disambiguator): `(display_name, mod_seg, type_seg, method_seg)`.
    Method(&'static str, &'static str, &'static str, &'static str),
}

impl EntryTarget {
    pub(crate) fn display(self) -> &'static str {
        match self {
            Self::Path(p) | Self::Method(p, _, _, _) => p,
        }
    }

    pub(crate) fn resolve(self, ir_text: &str) -> Option<String> {
        match self {
            Self::Path(p) => Some(p.to_string()),
            Self::Method(_, m, t, f) => find_method_symbol(ir_text, m, t, f),
        }
    }
}

/// Static specification of one lifted beachhead kernel.
#[derive(Clone, Copy)]
pub(crate) struct KernelSpec {
    /// Full Rust path or inherent method target in `recant_workloads` RV32IM IR.
    pub(crate) target: EntryTarget,
    /// Optional Baseline A whole-workload row for an upper-bound `N_CMOS`
    /// sanity check (valid when the kernel is a strict subset of that workload).
    pub(crate) whole_baseline_row: Option<&'static str>,
}

/// A Baseline A row over the same inputs as a whole entry, with how its
/// `M` reads against the entry (the Section 2b "Reads As" cell).
pub(crate) struct EntryBaselineRow {
    /// The Baseline A row label.
    pub(crate) row: &'static str,
    /// What its `retired` count is relative to the entry's own `N_CMOS`.
    pub(crate) reads_as: &'static str,
}

/// A read-only slice entry lifted whole at one stated capacity and profiled
/// on Baseline A's exact inputs (#704).
pub(crate) struct EntrySlice {
    /// The slice's pointer parameter in the IR (e.g. `data.0`).
    pub(crate) param: &'static str,
    /// The exact inputs the Baseline A firmware feeds this entry, in order.
    /// The capacity is the longest of them: a shorter input fills the slice
    /// with zero words past its length, which the program never reads.
    pub(crate) inputs: &'static [&'static [u8]],
    /// The native entry's result on each input, in order; every profiled
    /// run (R-MIR and PISA-T) must return it.
    pub(crate) outputs: &'static [u32],
}

impl EntrySlice {
    /// The stated slice capacity: the longest Baseline A input.
    pub(crate) fn capacity(&self) -> u32 {
        self.inputs.iter().map(|i| i.len()).max().unwrap_or(0) as u32
    }
}

/// `sha256::compress(h: &mut [u32; 8], block: &[u8; 64])` lifted whole on
/// its fixed arrays and called once per FIPS 180-4 padded block of each
/// Baseline A message, chaining `h` from `H(0)` (#726).
pub(crate) struct Sha256Blocks {
    /// The exact messages the Baseline A firmware digests, in order.
    pub(crate) messages: &'static [&'static [u8]],
    /// The FIPS 180-4 final hash state of each message, in order; the
    /// chained state of every profiled run (R-MIR and PISA-T) must end at it.
    pub(crate) digests: &'static [[u32; 8]],
}

/// How a whole entry is profiled on Baseline A's exact inputs.
pub(crate) enum EntryProfileSpec {
    /// One call per input, the slice lifted at the longest input (#704).
    Slice(EntrySlice),
    /// One `sha256::compress` call per padded block (#726).
    Sha256Blocks(Sha256Blocks),
    /// One `chacha20::block` call per keystream block (#766).
    Chacha20Blocks(Chacha20Blocks),
    /// One `pid::PidQ15::step` call per closed-loop sample (#781).
    PidClosedLoop(PidClosedLoop),
    /// One `poly1305::mac` call, the message slice at its length (#962).
    Poly1305Mac(Poly1305Mac),
    /// One `aes128::encrypt_block` call (#1025).
    Aes128Block(Aes128Block),
    WaveletD4,
    /// One `fir::filter_into` call, its sample loop lifted as a loop
    /// (#2039).
    FirFilter,
    /// `iir::CascadeQ14::push` lifted at 2 sections and called once per
    /// Baseline A sample, chaining state (#2225).
    IirCascade,
    /// One `xcorr::direct_into` call, its lag loop lifted as a loop (#2223).
    XcorrDirect,
}

/// A whole entry profiled on Baseline A's exact inputs and checked against
/// Baseline A rows over the same inputs.
pub(crate) struct EntryProfileCheck {
    pub(crate) profile: EntryProfileSpec,
    /// The first row is the same workload; later rows are other CMOS
    /// programs of the same function on the same inputs.
    pub(crate) baseline_rows: &'static [EntryBaselineRow],
}

/// Static specification of one beachhead workload.
pub(crate) struct WorkloadSpec {
    pub(crate) name: &'static str,
    pub(crate) domain: &'static str,
    pub(crate) baseline_rows: &'static [(&'static str, bool)],
    pub(crate) entry: EntryTarget,
    /// When set, the entry is lifted and profiled whole on Baseline A inputs.
    pub(crate) entry_profile: Option<EntryProfileCheck>,
    pub(crate) kernels: &'static [KernelSpec],
}

/// The inputs Baseline A's `crc32` and `crc32_table` workloads checksum
/// (`crates/recant-baseline/firmware/src/suite/checksum.rs`, `CRC32`; a
/// test pins the two copies equal).
pub(crate) const BASELINE_A_CRC32_INPUTS: [&[u8]; 2] =
    [b"123456789", b"The quick brown fox jumps over the lazy dog"];

/// `crc32::checksum` of each [`BASELINE_A_CRC32_INPUTS`] item (a test pins
/// them to the native function).
pub(crate) const BASELINE_A_CRC32_OUTPUTS: [u32; 2] = [0xCBF4_3926, 0x414F_A339];

/// The messages Baseline A's `sha256` workload digests
/// (`crates/recant-baseline/firmware/src/suite/crypto.rs`, `SHA256`; a test
/// pins the two copies equal).
pub(crate) const BASELINE_A_SHA256_MESSAGES: [&[u8]; 2] = [
    b"abc",
    b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
];

/// FIPS 180-4 (Appendix B.1, B.2) final hash state of each
/// [`BASELINE_A_SHA256_MESSAGES`] item (a test pins them to the native
/// `sha256::digest`).
pub(crate) const BASELINE_A_SHA256_DIGESTS: [[u32; 8]; 2] = [
    [
        0xba78_16bf,
        0x8f01_cfea,
        0x4141_40de,
        0x5dae_2223,
        0xb003_61a3,
        0x9617_7a9c,
        0xb410_ff61,
        0xf200_15ad,
    ],
    [
        0x248d_6a61,
        0xd206_38b8,
        0xe5c0_2693,
        0x0c3e_6039,
        0xa33c_e459,
        0x64ff_2167,
        0xf6ec_edd4,
        0x19db_06c1,
    ],
];

/// Single-source target for `pid::PidQ15::step` shared by the workload entry
/// and its profiled kernel row.
const PID_STEP_TARGET: EntryTarget = EntryTarget::Method(
    "recant_workloads::pid::PidQ15::step",
    "3pid",
    "6PidQ15",
    "4step",
);

/// The 12 beachhead workloads: 5 crypto, 7 DSP & control.
///
/// Each `baseline_rows` item is `(row_name, from_crc32_table_tsv)`.
pub(crate) const BEACHHEAD: [WorkloadSpec; 12] = [
    WorkloadSpec {
        name: "aes128",
        domain: "Crypto",
        baseline_rows: &[("aes128", false)],
        entry: EntryTarget::Path("recant_workloads::aes128::encrypt_block"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::Aes128Block(Aes128Block {
                key: BASELINE_A_AES128_KEY,
                plaintext: BASELINE_A_AES128_PLAINTEXT,
                ciphertext: FIPS_197_C1_CIPHERTEXT,
            }),
            baseline_rows: &[EntryBaselineRow {
                row: "aes128",
                reads_as: "same algorithm: upper bound on own `N_CMOS`",
            }],
        }),
        kernels: &[
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::aes128::sub_bytes_table"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::aes128::sbox"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::aes128::gmul"),
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "chacha20",
        domain: "Crypto",
        baseline_rows: &[("chacha20", false)],
        entry: EntryTarget::Path("recant_workloads::chacha20::block"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::Chacha20Blocks(Chacha20Blocks {
                key: BASELINE_A_CHACHA20_KEY,
                nonce: BASELINE_A_CHACHA20_NONCE,
                counter: 1,
                message: BASELINE_A_SUNSCREEN,
                ciphertext: &RFC_8439_CIPHERTEXT,
                keystream: &RFC_8439_KEYSTREAM,
            }),
            baseline_rows: &[EntryBaselineRow {
                row: "chacha20",
                reads_as: "upper bound on own `N_CMOS`: the row runs `encrypt` (`Vec`, the XOR, output) and harness work around `block`",
            }],
        }),
        kernels: &[
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::chacha20::rounds"),
                whole_baseline_row: Some("chacha20"),
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::chacha20::quarter_round"),
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "sha256",
        domain: "Crypto",
        baseline_rows: &[("sha256", false)],
        entry: EntryTarget::Path("recant_workloads::sha256::compress"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::Sha256Blocks(Sha256Blocks {
                messages: &BASELINE_A_SHA256_MESSAGES,
                digests: &BASELINE_A_SHA256_DIGESTS,
            }),
            baseline_rows: &[EntryBaselineRow {
                row: "sha256",
                reads_as: "upper bound on own `N_CMOS`: the row runs `digest` (padding, `Vec`, output) and harness work around `compress`",
            }],
        }),
        kernels: &[
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::sha256::round"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::sha256::schedule_step"),
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "poly1305",
        domain: "Crypto",
        baseline_rows: &[("poly1305", false)],
        entry: EntryTarget::Path("recant_workloads::poly1305::mac"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::Poly1305Mac(Poly1305Mac {
                key: BASELINE_A_POLY1305_KEY,
                message: BASELINE_A_POLY1305_MSG,
                capacity: 34,
                tag: RFC_8439_TAG,
            }),
            baseline_rows: &[EntryBaselineRow {
                row: "poly1305",
                reads_as: "same algorithm: upper bound on own `N_CMOS`",
            }],
        }),
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::poly1305::carry"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "crc32",
        domain: "Crypto",
        baseline_rows: &[("crc32", false), ("crc32_table", true)],
        entry: EntryTarget::Path("recant_workloads::crc32::checksum"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::Slice(EntrySlice {
                param: "data.0",
                inputs: &BASELINE_A_CRC32_INPUTS,
                outputs: &BASELINE_A_CRC32_OUTPUTS,
            }),
            baseline_rows: &[
                EntryBaselineRow {
                    row: "crc32",
                    reads_as: "same algorithm: upper bound on own `N_CMOS`",
                },
                EntryBaselineRow {
                    row: "crc32_table",
                    reads_as: "faster CMOS program of the same function",
                },
            ],
        }),
        kernels: &[
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::crc32::update_block"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::crc32::update_byte_table"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::crc32::update_byte"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::crc32::step"),
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "fir",
        domain: "DSP",
        baseline_rows: &[("fir", false)],
        entry: EntryTarget::Path("recant_workloads::fir::filter_into"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::FirFilter,
            baseline_rows: &[EntryBaselineRow {
                row: "fir",
                reads_as: "upper bound on own `N_CMOS`: the row runs `filter` (its `Vec`), output and harness work around `filter_into`",
            }],
        }),
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::fir::round_sat_q15"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "iir",
        domain: "DSP",
        baseline_rows: &[("iir", false)],
        entry: EntryTarget::Method(
            "recant_workloads::iir::CascadeQ14::push",
            "3iir",
            "10CascadeQ14",
            "4push",
        ),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::IirCascade,
            baseline_rows: &[EntryBaselineRow {
                row: "iir",
                reads_as: "upper bound on own `N_CMOS`: the row runs `filter_q14` (its `Vec` allocations and sample loop) and harness work around `CascadeQ14::push`",
            }],
        }),
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::iir::round_sat_q14"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "fft",
        domain: "DSP",
        baseline_rows: &[("fft", false)],
        entry: EntryTarget::Path("recant_workloads::fft::fft_q15"),
        entry_profile: None,
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::fft::quarter_cos_q15"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "xcorr",
        domain: "DSP",
        baseline_rows: &[("xcorr", false)],
        entry: EntryTarget::Path("recant_workloads::xcorr::direct_into"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::XcorrDirect,
            baseline_rows: &[EntryBaselineRow {
                row: "xcorr",
                reads_as: "upper bound on own `N_CMOS`: the row runs `direct` (its `Vec`), `peak_lag`, output and harness work around `direct_into`",
            }],
        }),
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::xcorr::fft_len"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "wavelet",
        domain: "DSP",
        baseline_rows: &[("wavelet_d4", false), ("wavelet_haar", false)],
        entry: EntryTarget::Path("recant_workloads::wavelet::d4_forward_int_inplace"),
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::WaveletD4,
            baseline_rows: &[EntryBaselineRow {
                row: "wavelet_d4",
                reads_as: "measured allocating D4 analysis on the same signal, including channel output and harness work",
            }],
        }),
        kernels: &[
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::wavelet::haar_step_int"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::wavelet::d4_step1_int"),
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::wavelet::d4_predict_int"),
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "ekf_q16",
        domain: "DSP",
        baseline_rows: &[("ekf_q16", false)],
        entry: EntryTarget::Method(
            "recant_workloads::ekf_q16::EkfQ16::predict",
            "7ekf_q16",
            "6EkfQ16",
            "7predict",
        ),
        entry_profile: None,
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::q16::wrap_angle"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "pid",
        domain: "Control",
        baseline_rows: &[("pid", false)],
        entry: PID_STEP_TARGET,
        entry_profile: Some(EntryProfileCheck {
            profile: EntryProfileSpec::PidClosedLoop(PidClosedLoop {
                gains_q16: PID_GAINS_Q16,
                output: PID_OUTPUT,
                setpoints: &PID_SETPOINTS,
                plant_shift: PID_PLANT_SHIFT,
                outputs: &BASELINE_A_PID_OUTPUTS,
                final_integ: BASELINE_A_PID_FINAL_INTEG,
            }),
            baseline_rows: &[EntryBaselineRow {
                row: "pid",
                reads_as: "upper bound on own `N_CMOS`: the row runs the closed-loop plant and harness around `PidQ15::step`",
            }],
        }),
        kernels: &[
            KernelSpec {
                target: PID_STEP_TARGET,
                whole_baseline_row: None,
            },
            KernelSpec {
                target: EntryTarget::Path("recant_workloads::pid::round_sat"),
                whole_baseline_row: None,
            },
        ],
    },
];

/// Find a mangled v0 method symbol in `ir` matching module, type, and method segments.
fn find_method_symbol(ir: &str, mod_seg: &str, type_seg: &str, method_seg: &str) -> Option<String> {
    for line in ir.lines() {
        if !line.starts_with("define ") {
            continue;
        }
        let Some(at) = line.find("@_R") else {
            continue;
        };
        let rest = &line[at + 1..];
        let Some(end) = rest.find('(') else {
            continue;
        };
        let sym = &rest[..end];
        if sym.contains("16recant_workloads")
            && sym.contains(mod_seg)
            && sym.contains(type_seg)
            && sym.ends_with(method_seg)
        {
            return Some(sym.to_string());
        }
    }
    None
}

/// Extract a concise, single-line summary of a lifter refusal message.
pub(crate) fn concise_reason(err: &str) -> String {
    let line = err.lines().next().unwrap_or(err).trim();
    let Some(i) = line.find("unsupported ") else {
        return line.chars().take(90).collect();
    };
    let tail = &line[i + "unsupported ".len()..];
    if tail.starts_with("a slice parameter") {
        let short = tail
            .split(": the data memory")
            .next()
            .unwrap_or(tail)
            .trim();
        return short.chars().take(90).collect();
    }
    let before = tail.split(": the lifter").next().unwrap_or(tail).trim();
    if let Some(idx) = before.rfind("` (") {
        let hint = before[idx + 3..].trim_end_matches(')').trim();
        if !hint.is_empty() {
            return hint.chars().take(90).collect();
        }
    }
    before.chars().take(90).collect()
}

/// Concise single-line reason when `recant_baseline::kernel::count` refuses a kernel.
pub(crate) fn concise_cmos_reason(err: &str) -> String {
    let first = err.lines().next().unwrap_or(err).trim();
    if err.contains("mismatched types") {
        return "parameter/return type outside PicoRV32 kernel harness scalar set (e.g. i64)"
            .to_string();
    }
    if let Some(idx) = first.find(" calls ") {
        return format!("helper{}", &first[idx..])
            .chars()
            .take(90)
            .collect();
    }
    first.chars().take(90).collect()
}
