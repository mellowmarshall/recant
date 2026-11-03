//! The yosys synthesis script: PicoRV32 with [`design::CORE_PARAMS`],
//! flattened and mapped onto the ASAP7 RVT TT cells, in the order of the
//! ORFS synthesis steps (flop mapping, ABC with the clock period as its
//! delay target, tie cells, buffered ports). For the clock-gated design,
//! yosys's `clockgate` runs before flop mapping, on the generic flops that
//! still carry their enables: each group of flops with the same clock and
//! enable becomes an ICG cell from the flop Liberty file and enable-less
//! flops (its scan-enable pin tied low).

use crate::design::{self, Gating};
use std::fmt::Write as _;
use std::path::Path;

fn dont_use_flags(gating: Gating) -> String {
    gating
        .dont_use()
        .iter()
        .map(|c| format!(" -dont_use {c}"))
        .collect()
}

/// The script; `libs` are the unpacked Liberty files, `seq` the flop one.
pub fn script(
    gating: Gating,
    rtl: &Path,
    libs: &[&Path],
    seq: &Path,
    netlist: &Path,
    stat: &Path,
) -> String {
    let dont_use = || dont_use_flags(gating);
    let mut s = String::new();
    for l in libs {
        let _ = writeln!(s, "read_liberty -lib {}", l.display());
    }
    let _ = writeln!(s, "read_verilog -defer {}", rtl.display());
    let params: String = design::CORE_PARAMS
        .iter()
        .map(|(k, v)| format!(" -chparam {k} {v}"))
        .collect();
    let _ = writeln!(s, "hierarchy -check -top {}{params}", design::TOP);
    let _ = writeln!(s, "synth -top {} -flatten", design::TOP);
    s.push_str("opt -purge\n");
    if gating == Gating::Gated {
        let _ = writeln!(
            s,
            "clockgate -liberty {}{} -min_net_size {}",
            seq.display(),
            dont_use(),
            design::ICG_MIN_FLOPS
        );
    }
    let _ = writeln!(s, "dfflibmap -liberty {}{}", seq.display(), dont_use());
    s.push_str("opt\n");
    let liberty: String = libs
        .iter()
        .map(|l| format!(" -liberty {}", l.display()))
        .collect();
    let _ = writeln!(s, "abc -D {}{liberty}{}", design::PERIOD_PS, dont_use());
    let _ = writeln!(
        s,
        "hilomap -singleton -hicell {} H -locell {} L",
        design::TIE_HI,
        design::TIE_LO
    );
    s.push_str("setundef -zero\nsplitnets\nopt_clean -purge\n");
    let _ = writeln!(s, "insbuf -buf {} A Y", design::MIN_BUF);
    s.push_str("check -assert\n");
    let _ = writeln!(s, "tee -o {} stat{liberty}", stat.display());
    let _ = writeln!(
        s,
        "write_verilog -noattr -noexpr -nohex -nodec {}",
        netlist.display()
    );
    s
}
