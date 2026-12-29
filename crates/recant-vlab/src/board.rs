use crate::{
    Result,
    case::{Case, Tank},
    coils::Coil,
    energy::{Energy, Meter, Window},
};

pub(crate) fn ledger(w: Window, case: &Case, coil: Option<Coil>) -> Result<Energy> {
    let mut m = Meter::new(w);
    supplies(&mut m, case)?;
    traces(&mut m, case)?;
    if let Some(coil) = coil {
        tank(&mut m, case, coil)?;
    }
    if case.drive {
        for k in 0..4 {
            let gen_node = format!("gen{k}");
            let sh = format!("sh{k}");
            let board = if case.jumper {
                format!("tk{k}")
            } else {
                format!("cj{k}")
            };
            m.driver(&gen_node)?;
            m.r(&gen_node, &sh, case.drive_ohm, "generator_ohm")?;
            m.r(&sh, &board, case.shunt_ohm, "shunt")?;
            if !case.jumper {
                m.r(&format!("tk{k}"), "star", 1e4, "star_divider")?;
            }
        }
    }
    for (i, (node, kind)) in case.probes.iter().enumerate() {
        let (tip, cap, leak, lead, r) = match kind.as_str() {
            "passive" => (50., 10e-12, 10e6, 120e-9, 0.2),
            "active" => (20., 1e-12, 1e6, 5e-9, 0.05),
            "dummy" => (0.1, 10e-12, 1e12, 0.5e-9, 0.02),
            _ => return Err("unknown probe".into()),
        };
        let (p, g, h) = (
            format!("probe{i}"),
            format!("probe{i}g"),
            format!("probe{i}h"),
        );
        m.r(node, &p, tip, "probe")?;
        m.c(&p, &g, cap, "probe_field")?;
        m.r(&p, &g, leak, "probe")?;
        m.l(&p, lead, "probe_field")?;
        m.r(&h, "pgnd", r, "probe")?;
        m.r(&g, &h, 300., "probe")?;
    }
    m.r("b_obs", "pgnd", 1e6, "pdn")?;
    m.r("b_dat", "pgnd", 1e6, "pdn")?;
    m.c("b_obs", "pgnd", 2e-12, "trace_field")?;
    m.c(
        "b_dat",
        "pgnd",
        if case.aggressor { 15e-12 } else { 2e-12 },
        "trace_field",
    )?;
    crate::package::measure(&mut m, case)?;
    m.finish()
}

fn decap(m: &mut Meter, tag: &str, node: &str, c: f64, r: f64, l: f64) -> Result<()> {
    let (a, b) = (format!("dk_{tag}a"), format!("dk_{tag}b"));
    m.l(&format!("dk_{tag}"), l, "board_decap")?;
    m.r(&a, &b, r, "board_decap")?;
    m.r(node, &a, 10., "board_decap")?;
    m.c(&b, "pgnd", c, "board_decap")
}

fn supplies(m: &mut Meter, c: &Case) -> Result<()> {
    m.source("bat", "vbatp", "pgnd", "battery")?;
    if c.board_pdn {
        m.r("vbatp", "vcab", c.supply_ohm, "pdn")?;
        m.l("cab", c.supply_h, "pdn_field")?;
        decap(m, "blk", "vbrd", c.bulk_f, c.bulk_esr_ohm, 1e-9)?;
    } else {
        m.r("vbatp", "vbrd", 0.01, "pdn")?;
    }
    for rail in ["vcore", "vpil"] {
        let node = format!("b_{rail}");
        m.r("vbrd", &node, if c.board_pdn { 0.1 } else { 0.01 }, "pdn")?;
        if c.board_pdn {
            decap(m, rail, &node, c.bulk_f / 5., 0.1, 0.5e-9)?;
        }
    }
    m.source("io", "viop", "pgnd", "io_supply")?;
    m.r("viop", "b_vio", c.vio_ohm, "pdn")?;
    if c.board_pdn {
        decap(m, "vio", "b_vio", c.bulk_f, 0.1, 0.8e-9)?;
    }
    let share = c.star_settled_v.map_or(0.5, |v| v / c.vdd);
    m.c("vbrd", "star", 9.4e-9 * share, "star_field")?;
    m.c("star", "pgnd", 9.4e-9 * (1. - share), "star_field")?;
    m.r("vbrd", "star", c.star_ohm, "star_divider")?;
    m.r("star", "pgnd", c.star_ohm, "star_divider")?;
    m.r("star", "b_star", 0.05, "star_divider")?;
    if c.star_drive_ohm > 0. {
        m.source("star", "stard", "pgnd", "star_supply")?;
        if c.star_release_s > 0. {
            m.nonlinear("stardm", "stard", "star", "star_divider")?;
        } else {
            m.r("stard", "star", c.star_drive_ohm, "star_divider")?;
        }
    }
    Ok(())
}

fn traces(m: &mut Meter, c: &Case) -> Result<()> {
    let mm = c.trace_mm;
    for k in 0..4 {
        let (tk, cj, jp, cog) = (
            format!("tk{k}"),
            format!("cj{k}"),
            format!("jp{k}"),
            format!("cog{k}"),
        );
        for (kind, node) in [("tk", &tk), ("ck", &cj)] {
            let pt = format!("pt_{kind}{k}");
            m.l(&pt, 0.7e-9 * mm, "trace_field")?;
            m.r(&pt, &format!("b_{kind}{k}"), 1e-3 * mm, "trace_copper")?;
            m.r(node, &pt, 20. * mm, "trace_copper")?;
            m.c(node, "pgnd", 0.12e-12 * mm, "trace_field")?;
        }
        m.c(&tk, &cj, 0.01e-12 * mm + 0.3e-12, "trace_field")?;
        if c.jumper {
            m.l(&jp, 3e-9, "trace_field")?;
            m.r(&jp, &cj, 0.02, "trace_copper")?;
            m.r(&tk, &jp, 100., "trace_copper")?;
        }
        m.r(&tk, &cog, 0.05, "board_trim")?;
        m.c(
            &cog,
            "pgnd",
            c.board_trim_pf[k].max(1e-3) * 1e-12,
            "board_trim",
        )?;
    }
    m.c("cj3", "tk2", 0.01e-12 * mm, "trace_field")?;
    m.c("cj1", "tk0", 0.01e-12 * mm, "trace_field")
}

fn tank(m: &mut Meter, c: &Case, coil: Coil) -> Result<()> {
    let pair = c.tank == Tank::Pair;
    for k in 0..4 {
        let node = format!("tk{k}");
        m.l(&format!("t{k}"), coil.l_h, "coil_field")?;
        m.r(
            &format!("cz{k}"),
            if pair && k >= 2 { &node } else { "star" },
            coil.rac_ohm,
            "coil_copper",
        )?;
        m.c(&node, "star", coil.cp_f, "coil_field")?;
        if coil.rcore_ohm <= 1e14 {
            if c.coil_json.is_none() && c.coil != "air" {
                m.nonlinear(&format!("rct{k}m"), &node, "star", "coil_core")?;
            } else {
                let factor = if pair { 1. + c.coupling } else { 1. };
                m.r(&node, "star", coil.rcore_ohm * factor, "coil_core")?;
            }
        }
    }
    if pair {
        for (i, j) in [(0, 2), (1, 3)] {
            m.mutual(
                &format!("t{i}"),
                &format!("t{j}"),
                c.coupling * coil.l_h,
                "coil_field",
            )?;
            m.c(
                &format!("tk{i}"),
                &format!("tk{j}"),
                c.interwinding_pf * 1e-12,
                "coil_field",
            )?;
        }
    }
    Ok(())
}
