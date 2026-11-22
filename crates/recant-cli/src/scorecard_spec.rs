//! Static beachhead workload catalog and symbol/reason helpers for the scorecard (#52).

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
    /// Baseline A rows over the same inputs that PISA-T is checked against.
    /// The first is the same algorithm (its `retired` count bounds the
    /// entry's own `N_CMOS` from above: it adds harness work); later rows
    /// are other CMOS programs of the same function on the same inputs.
    pub(crate) whole_baseline_rows: &'static [&'static str],
}

impl EntrySlice {
    /// The stated slice capacity: the longest Baseline A input.
    pub(crate) fn capacity(&self) -> u32 {
        self.inputs.iter().map(|i| i.len()).max().unwrap_or(0) as u32
    }
}

/// Static specification of one beachhead workload.
pub(crate) struct WorkloadSpec {
    pub(crate) name: &'static str,
    pub(crate) domain: &'static str,
    pub(crate) baseline_rows: &'static [(&'static str, bool)],
    pub(crate) entry: EntryTarget,
    /// When set, the entry is lifted at a slice capacity and profiled whole.
    pub(crate) entry_slice: Option<EntrySlice>,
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
        entry_slice: None,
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
        entry: EntryTarget::Path("recant_workloads::chacha20::encrypt"),
        entry_slice: None,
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
        entry_slice: None,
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
        entry_slice: None,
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
        entry_slice: Some(EntrySlice {
            param: "data.0",
            inputs: &BASELINE_A_CRC32_INPUTS,
            outputs: &BASELINE_A_CRC32_OUTPUTS,
            whole_baseline_rows: &["crc32", "crc32_table"],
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
        entry: EntryTarget::Path("recant_workloads::fir::filter"),
        entry_slice: None,
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::fir::round_sat_q15"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "iir",
        domain: "DSP",
        baseline_rows: &[("iir", false)],
        entry: EntryTarget::Path("recant_workloads::iir::filter_q14"),
        entry_slice: None,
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
        entry_slice: None,
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::fft::quarter_cos_q15"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "xcorr",
        domain: "DSP",
        baseline_rows: &[("xcorr", false)],
        entry: EntryTarget::Path("recant_workloads::xcorr::direct"),
        entry_slice: None,
        kernels: &[KernelSpec {
            target: EntryTarget::Path("recant_workloads::xcorr::fft_len"),
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "wavelet",
        domain: "DSP",
        baseline_rows: &[("wavelet_d4", false), ("wavelet_haar", false)],
        entry: EntryTarget::Path("recant_workloads::wavelet::d4_forward_int"),
        entry_slice: None,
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
        entry_slice: None,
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
        entry_slice: None,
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
