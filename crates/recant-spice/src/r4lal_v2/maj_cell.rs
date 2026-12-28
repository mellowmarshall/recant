#![doc = "2-TG-depth joint-symbol Cuccaro MAJ reversible primitive netlist emitter across GF180MCU and ASAP7."]

use super::cells::{CoreNetlist, MosEmitter, SymbolKey, SymbolNode};
use super::orbit::{MajSymKind, is_maj_symbol_active, prev_word, unpack3};
use super::spec::{AluCell, ProcessNode};

pub(super) fn emit_maj_core(
    node: ProcessNode,
    copies: usize,
    init_word: u8,
    c_wire_ff: f64,
    clk_prefix: &str,
    four_stage_track: bool,
) -> CoreNetlist {
    let mut em = MosEmitter::new(node);
    let mut symbols = Vec::new();
    let cap = c_wire_ff * copies as f64;
    let pair_of = |st: usize, nm: &str| -> (String, String) {
        (format!("m{st}_{nm}h"), format!("m{st}_{nm}l"))
    };
    let mut reg = |em: &mut MosEmitter, st: usize, nm: &str, kind: MajSymKind, k0: u8, k1: u8| {
        let (hi, lo) = pair_of(st, nm);
        em.wire_cap(&hi, cap);
        em.wire_cap(&lo, cap);
        symbols.push(SymbolNode {
            stage: st,
            hi,
            lo,
            key: SymbolKey::Maj { kind, k0, k1 },
        });
    };

    for z in 0..=1u8 {
        reg(&mut em, 0, &format!("a{z}"), MajSymKind::A, z, 0);
        reg(&mut em, 0, &format!("c{z}"), MajSymKind::C, z, 0);
        reg(&mut em, 1, &format!("a{z}"), MajSymKind::A, z, 0);
        reg(&mut em, 1, &format!("p{z}"), MajSymKind::P, z, 0);
        reg(&mut em, 2, &format!("p{z}"), MajSymKind::P, z, 0);
        reg(&mut em, 2, &format!("a{z}"), MajSymKind::A, z, 0);
        reg(&mut em, 3, &format!("p{z}"), MajSymKind::P, z, 0);
        reg(&mut em, 3, &format!("q{z}"), MajSymKind::Q, z, 0);
        reg(&mut em, 3, &format!("g{z}"), MajSymKind::G, z, 0);
    }
    for x in 0..=1u8 {
        for y in 0..=1u8 {
            reg(&mut em, 0, &format!("ab{x}{y}"), MajSymKind::Pair, x, y);
            reg(&mut em, 1, &format!("ac{x}{y}"), MajSymKind::Pair, x, y);
            reg(&mut em, 2, &format!("pq{x}{y}"), MajSymKind::Pair, x, y);
            reg(&mut em, 3, &format!("ga{x}{y}"), MajSymKind::Pair, x, y);
        }
    }

    let drv = |em: &mut MosEmitter,
               q: &(String, String),
               en: &(String, String),
               src: &(String, String)| {
        em.unit_tg_mos(&q.0, &en.0, &src.0, false, copies, "0");
        em.unit_tg_mos(&q.0, &en.1, &src.0, true, copies, "vdd");
        em.unit_tg_mos(&q.1, &en.0, &src.1, false, copies, "0");
        em.unit_tg_mos(&q.1, &en.1, &src.1, true, copies, "vdd");
    };
    let kp = |em: &mut MosEmitter, q: &(String, String), dis: &(String, String)| {
        em.unit_keeper_mos(&q.0, &dis.0, "0", false, copies, 1, "0");
        em.unit_keeper_mos(&q.1, &dis.1, "vdd", true, copies, 1, "vdd");
    };
    let p_src: [(String, String); 4] = std::array::from_fn(|k| {
        (
            format!("{clk_prefix}{k}"),
            format!("{clk_prefix}{}", (k + 2) % 4),
        )
    });

    for z in 0..=1u8 {
        let q = pair_of(0, &format!("a{z}"));
        drv(&mut em, &q, &pair_of(3, &format!("p{z}")), &p_src[0]);
        kp(&mut em, &q, &pair_of(3, &format!("p{}", 1 - z)));
        drv(&mut em, &q, &pair_of(1, &format!("a{z}")), &p_src[0]);
        kp(&mut em, &q, &pair_of(1, &format!("a{}", 1 - z)));
        let qc = pair_of(0, &format!("c{z}"));
        for g in 0..=1u8 {
            drv(
                &mut em,
                &qc,
                &pair_of(3, &format!("ga{g}{}", g ^ z)),
                &p_src[0],
            );
            kp(&mut em, &qc, &pair_of(3, &format!("ga{g}{}", g ^ (1 - z))));
            drv(&mut em, &qc, &pair_of(1, &format!("ac{g}{z}")), &p_src[0]);
            kp(&mut em, &qc, &pair_of(1, &format!("ac{g}{}", 1 - z)));
        }
        let q1a = pair_of(1, &format!("a{z}"));
        drv(&mut em, &q1a, &pair_of(0, &format!("a{z}")), &p_src[1]);
        kp(&mut em, &q1a, &pair_of(0, &format!("a{}", 1 - z)));
        drv(&mut em, &q1a, &pair_of(2, &format!("a{z}")), &p_src[1]);
        kp(&mut em, &q1a, &pair_of(2, &format!("a{}", 1 - z)));
        let q1p = pair_of(1, &format!("p{z}"));
        for a in 0..=1u8 {
            drv(
                &mut em,
                &q1p,
                &pair_of(0, &format!("ab{a}{}", a ^ z)),
                &p_src[1],
            );
            kp(&mut em, &q1p, &pair_of(0, &format!("ab{a}{}", a ^ (1 - z))));
        }
        drv(&mut em, &q1p, &pair_of(2, &format!("p{z}")), &p_src[1]);
        kp(&mut em, &q1p, &pair_of(2, &format!("p{}", 1 - z)));
        let q2p = pair_of(2, &format!("p{z}"));
        drv(&mut em, &q2p, &pair_of(1, &format!("p{z}")), &p_src[2]);
        kp(&mut em, &q2p, &pair_of(1, &format!("p{}", 1 - z)));
        drv(&mut em, &q2p, &pair_of(3, &format!("p{z}")), &p_src[2]);
        kp(&mut em, &q2p, &pair_of(3, &format!("p{}", 1 - z)));
        let q2a = pair_of(2, &format!("a{z}"));
        drv(&mut em, &q2a, &pair_of(1, &format!("a{z}")), &p_src[2]);
        kp(&mut em, &q2a, &pair_of(1, &format!("a{}", 1 - z)));
        for g in 0..=1u8 {
            drv(&mut em, &q2a, &pair_of(3, &format!("ga{g}{z}")), &p_src[2]);
            kp(&mut em, &q2a, &pair_of(3, &format!("ga{g}{}", 1 - z)));
        }
        let q3p = pair_of(3, &format!("p{z}"));
        drv(&mut em, &q3p, &pair_of(2, &format!("p{z}")), &p_src[3]);
        kp(&mut em, &q3p, &pair_of(2, &format!("p{}", 1 - z)));
        drv(&mut em, &q3p, &pair_of(0, &format!("a{z}")), &p_src[3]);
        kp(&mut em, &q3p, &pair_of(0, &format!("a{}", 1 - z)));
        let q3q = pair_of(3, &format!("q{z}"));
        for p in 0..=1u8 {
            drv(&mut em, &q3q, &pair_of(2, &format!("pq{p}{z}")), &p_src[3]);
            kp(&mut em, &q3q, &pair_of(2, &format!("pq{p}{}", 1 - z)));
            drv(&mut em, &q3q, &pair_of(0, &format!("ab{p}{z}")), &p_src[3]);
            kp(&mut em, &q3q, &pair_of(0, &format!("ab{p}{}", 1 - z)));
        }
        let q3g = pair_of(3, &format!("g{z}"));
        for x in 0..=1u8 {
            for y in 0..=1u8 {
                let p2 = pair_of(2, &format!("pq{x}{y}"));
                let p0 = pair_of(0, &format!("ab{x}{y}"));
                if (x & y) == z {
                    drv(&mut em, &q3g, &p2, &p_src[3]);
                    drv(&mut em, &q3g, &p0, &p_src[3]);
                } else {
                    kp(&mut em, &q3g, &p2);
                    kp(&mut em, &q3g, &p0);
                }
            }
        }
    }

    for x in 0..=1u8 {
        for y in 0..=1u8 {
            let q0 = pair_of(0, &format!("ab{x}{y}"));
            let s0 = pair_of(0, &format!("a{x}"));
            drv(&mut em, &q0, &pair_of(3, &format!("q{y}")), &s0);
            kp(&mut em, &q0, &pair_of(3, &format!("q{}", 1 - y)));
            drv(&mut em, &q0, &pair_of(1, &format!("p{}", x ^ y)), &s0);
            kp(&mut em, &q0, &pair_of(1, &format!("p{}", 1 - (x ^ y))));
            kp(&mut em, &q0, &pair_of(3, &format!("p{}", 1 - x)));
            kp(&mut em, &q0, &pair_of(1, &format!("a{}", 1 - x)));

            let q1 = pair_of(1, &format!("ac{x}{y}"));
            let s1 = pair_of(1, &format!("a{x}"));
            drv(&mut em, &q1, &pair_of(0, &format!("c{y}")), &s1);
            kp(&mut em, &q1, &pair_of(0, &format!("c{}", 1 - y)));
            for p in 0..=1u8 {
                drv(&mut em, &q1, &pair_of(2, &format!("pq{p}{}", x ^ y)), &s1);
                kp(&mut em, &q1, &pair_of(2, &format!("pq{p}{}", 1 - (x ^ y))));
            }
            kp(&mut em, &q1, &pair_of(0, &format!("a{}", 1 - x)));
            kp(&mut em, &q1, &pair_of(2, &format!("a{}", 1 - x)));

            let q2 = pair_of(2, &format!("pq{x}{y}"));
            let s2 = pair_of(2, &format!("p{x}"));
            for a in 0..=1u8 {
                drv(&mut em, &q2, &pair_of(1, &format!("ac{a}{}", a ^ y)), &s2);
                kp(&mut em, &q2, &pair_of(1, &format!("ac{a}{}", a ^ (1 - y))));
            }
            drv(&mut em, &q2, &pair_of(3, &format!("q{y}")), &s2);
            kp(&mut em, &q2, &pair_of(3, &format!("q{}", 1 - y)));
            kp(&mut em, &q2, &pair_of(1, &format!("p{}", 1 - x)));
            kp(&mut em, &q2, &pair_of(3, &format!("p{}", 1 - x)));

            let q3 = pair_of(3, &format!("ga{x}{y}"));
            let s3 = pair_of(3, &format!("g{x}"));
            drv(&mut em, &q3, &pair_of(2, &format!("a{y}")), &s3);
            kp(&mut em, &q3, &pair_of(2, &format!("a{}", 1 - y)));
            drv(&mut em, &q3, &pair_of(0, &format!("c{}", x ^ y)), &s3);
            kp(&mut em, &q3, &pair_of(0, &format!("c{}", 1 - (x ^ y))));
            for u in 0..=1u8 {
                for v in 0..=1u8 {
                    if (u & v) != x {
                        kp(&mut em, &q3, &pair_of(2, &format!("pq{u}{v}")));
                        kp(&mut em, &q3, &pair_of(0, &format!("ab{u}{v}")));
                    }
                }
            }
        }
    }

    let w0 = unpack3(init_word);
    let w_prev = unpack3(prev_word(AluCell::CuccaroMaj, init_word));
    for sym in &symbols {
        let st = sym.stage;
        if !four_stage_track && st != 0 && st != 3 {
            continue;
        }
        let triple = if st == 0 { w0 } else { w_prev };
        let good = match sym.key {
            SymbolKey::Maj { kind, k0, k1 } => is_maj_symbol_active(st, kind, k0, k1, triple),
            SymbolKey::Indexed { .. } => false,
        };
        let (sh, sl) = if four_stage_track {
            if good {
                (
                    format!("{clk_prefix}{st}"),
                    format!("{clk_prefix}{}", (st + 2) % 4),
                )
            } else {
                ("0".into(), "vdd".into())
            }
        } else if good {
            ("vdd".into(), "0".into())
        } else {
            ("0".into(), "vdd".into())
        };
        em.unit_tg_mos(&sym.hi, "ld", &sh, false, copies, "0");
        em.unit_tg_mos(&sym.hi, "ldb", &sh, true, copies, "vdd");
        em.unit_tg_mos(&sym.lo, "ld", &sl, false, copies, "0");
        em.unit_tg_mos(&sym.lo, "ldb", &sl, true, copies, "vdd");
    }

    CoreNetlist {
        body: em.out,
        mos_instances: em.count,
        symbols,
    }
}
