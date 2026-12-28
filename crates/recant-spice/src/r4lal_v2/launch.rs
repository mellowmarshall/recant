#![doc = "Battery-only RC launch controller, start-10 quadrature launch switches, and optional cross-coupled assist."]

use std::fmt::Write as _;

use super::cells::MosEmitter;
use super::spec::{AluCell, ProcessNode, V2Spec};

pub(super) fn emit_launch_and_assist(
    spec: &V2Spec,
    boot_frac: f64,
    toff_frac: f64,
    assist_units: u32,
    start_index: usize,
) -> (String, usize) {
    let tper = 1.0 / spec.freq_hz;
    let mut em = MosEmitter::new(spec.node);
    em.count = start_index;

    match spec.node {
        ProcessNode::Gf180mcu => {
            emit_gf180_launch(&mut em, spec, tper, boot_frac, toff_frac, assist_units)
        }
        ProcessNode::Asap7 => {
            emit_asap7_launch(&mut em, spec, tper, boot_frac, toff_frac, assist_units)
        }
    }

    (em.out, em.count)
}

fn emit_gf180_launch(
    em: &mut MosEmitter,
    spec: &V2Spec,
    tper: f64,
    boot_frac: f64,
    toff_frac: f64,
    assist_units: u32,
) {
    let f_mhz = spec.freq_hz * 1.0e-6;
    let mult = (spec.copies / 128).max(1);
    let inv = |em: &mut MosEmitter, z: &str, u: &str, sc: f64| {
        em.gf180_mos(z, u, "0", false, 10.0 * sc, mult, "0");
        em.gf180_mos(z, u, "launch", true, 20.0 * sc, mult, "launch");
    };
    for (z, delay) in [("ld", toff_frac), ("init", boot_frac)] {
        let r_rc = ((delay - 0.017) * tper) / (0.693 * 1.0e-12);
        let _ = writeln!(em.out, "R{z} launch rc{z} {r_rc:.9e}");
        let _ = writeln!(em.out, "C{z} rc{z} 0 1p");
        inv(em, &format!("n{z}"), &format!("rc{z}"), 0.15);
        inv(em, &format!("b{z}"), &format!("n{z}"), 1.0);
        inv(em, z, &format!("b{z}"), 5.0 * f_mhz);
    }
    inv(em, "ldb", "ld", 4.0 * f_mhz);
    inv(em, "initb", "init", 2.0 * f_mhz);

    let bootw = match spec.cell {
        AluCell::Q2Fredkin => 1.5,
        AluCell::Xor2Cnot => 1.05,
        AluCell::CuccaroMaj => 1.65,
    };
    em.gf180_mos("d0", "init", "0", false, 10.0 * bootw * f_mhz, mult, "0");
    em.gf180_mos(
        "d2",
        "initb",
        "launch",
        true,
        20.0 * bootw * f_mhz,
        mult,
        "launch",
    );
    for (pp, pmos) in [(0usize, false), (1usize, true)] {
        let ww = (if pmos { 20.0 } else { 10.0 }) * bootw * f_mhz;
        let bulk = if pmos { "launch" } else { "0" };
        let g_i = if pmos { "initb" } else { "init" };
        let g_in = if pmos { "init" } else { "initb" };
        let g_ld = if pmos { "ldb" } else { "ld" };
        let eq = format!("eq{pp}");
        let ta = format!("ta{pp}");
        em.gf180_mos("d1", g_i, "d3", pmos, ww * 2.0, mult, bulk);
        em.gf180_mos("d1", g_i, "sboot", pmos, ww * 2.0, mult, bulk);
        em.gf180_mos("d0", g_in, &eq, pmos, ww * 3.0, mult, bulk);
        em.gf180_mos(&eq, g_ld, "d2", pmos, ww * 3.0, mult, bulk);
        em.gf180_mos(
            if pmos { "d3" } else { "d1" },
            g_in,
            &ta,
            pmos,
            ww * 1.5,
            mult,
            bulk,
        );
        em.gf180_mos(
            &ta,
            g_ld,
            if pmos { "launch" } else { "0" },
            pmos,
            ww * 1.5,
            mult,
            bulk,
        );
    }
    for net in [
        "ld", "init", "ldb", "initb", "eq0", "eq1", "ta0", "ta1", "rcld", "rcinit", "nld", "ninit",
        "bld", "binit",
    ] {
        em.wire_cap(net, 5.0);
    }
    if assist_units > 0 {
        let w_n = f64::from(assist_units) * 0.01 * mult as f64;
        for k in 0..4usize {
            let dk = format!("d{k}");
            let opp = format!("d{}", (k + 2) % 4);
            em.gf180_mos(&dk, &opp, "0", false, w_n, 1, "0");
            em.gf180_mos(&dk, &opp, "osc", true, w_n * 3.0, 1, "osc");
        }
    }
}

fn emit_asap7_launch(
    em: &mut MosEmitter,
    spec: &V2Spec,
    tper: f64,
    boot_frac: f64,
    toff_frac: f64,
    assist_units: u32,
) {
    let scale = (spec.copies as f64 / 1024.0) * (spec.freq_hz * 1.0e-9);
    let inv = |em: &mut MosEmitter, z: &str, u: &str, nf: usize| {
        em.asap7_mos(z, u, "launch", true, nf, "launch");
        em.asap7_mos(z, u, "0", false, nf, "0");
    };
    let c_rc = 50.0e-15;
    for (z, delay) in [("ld", toff_frac), ("init", boot_frac)] {
        let r_rc = ((delay - 0.017) * tper) / (0.693 * c_rc);
        let _ = writeln!(em.out, "R_{z} launch rc{z} {r_rc:.9e}");
        let _ = writeln!(em.out, "C_{z} rc{z} 0 {c_rc:.6e}");
        inv(
            em,
            &format!("n{z}"),
            &format!("rc{z}"),
            ((12.0 * scale).round() as usize).max(4),
        );
        inv(
            em,
            &format!("b{z}"),
            &format!("n{z}"),
            ((60.0 * scale).round() as usize).max(12),
        );
        inv(
            em,
            z,
            &format!("b{z}"),
            ((260.0 * scale).round() as usize).max(40),
        );
    }
    inv(em, "ldb", "ld", ((200.0 * scale).round() as usize).max(32));
    inv(
        em,
        "initb",
        "init",
        ((120.0 * scale).round() as usize).max(20),
    );

    let nf_sw = ((360.0 * scale).round() as usize).max(80);
    em.asap7_mos("d0", "init", "0", false, nf_sw, "0");
    em.asap7_mos("d2", "initb", "launch", true, nf_sw, "launch");
    for (pp, pmos) in [(0usize, false), (1usize, true)] {
        let bulk = if pmos { "launch" } else { "0" };
        let g_i = if pmos { "initb" } else { "init" };
        let g_in = if pmos { "init" } else { "initb" };
        let g_ld = if pmos { "ldb" } else { "ld" };
        let eq = format!("eq{pp}");
        let ta = format!("ta{pp}");
        em.asap7_mos("d1", g_i, "d3", pmos, nf_sw * 2, bulk);
        em.asap7_mos("d1", g_i, "sboot", pmos, nf_sw * 2, bulk);
        em.asap7_mos("d0", g_in, &eq, pmos, nf_sw * 3, bulk);
        em.asap7_mos(&eq, g_ld, "d2", pmos, nf_sw * 3, bulk);
        em.asap7_mos(
            if pmos { "d3" } else { "d1" },
            g_in,
            &ta,
            pmos,
            (nf_sw * 3) / 2,
            bulk,
        );
        em.asap7_mos(
            &ta,
            g_ld,
            if pmos { "launch" } else { "0" },
            pmos,
            (nf_sw * 3) / 2,
            bulk,
        );
    }
    if assist_units > 0 {
        for k in 0..4usize {
            let dk = format!("d{k}");
            let opp = format!("d{}", (k + 2) % 4);
            em.asap7_mos(&dk, &opp, "0", false, assist_units as usize, "0");
            em.asap7_mos(&dk, &opp, "osc", true, assist_units as usize, "osc");
        }
    }
}
