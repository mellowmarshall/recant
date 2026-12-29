use crate::{Result, case::Case, energy::Meter};

const SIDES: [&[(usize, &str)]; 4] = [
    &[(1, "vcore"), (2, "vss"), (3, "obs"), (4, "dat"), (7, "vio")],
    &[(11, "vss"), (20, "vio")],
    &[(28, "vss"), (29, "vpil"), (30, "star")],
    &[
        (31, "tk3"),
        (32, "ck3"),
        (33, "tk2"),
        (34, "ck2"),
        (35, "vss"),
        (36, "tk1"),
        (37, "ck1"),
        (38, "tk0"),
        (39, "ck0"),
        (40, "vss"),
    ],
];

fn board(name: &str) -> String {
    if name == "vss" {
        "pgnd".into()
    } else {
        format!("b_{name}")
    }
}

fn wires(m: &mut Meter, c: &Case) -> Result<()> {
    let length = c.wire_mm * 1e-3;
    let scale = 2e-7 * length;
    for side in SIDES {
        for (i, &(pin, name)) in side.iter().enumerate() {
            let node = board(name);
            let wire = format!("w{pin}");
            let die = if name == "vss" {
                "0".into()
            } else {
                format!("d_{name}")
            };
            m.l(
                &wire,
                scale * ((2. * length / 12.5e-6).ln() - 0.75),
                "bond_field",
            )?;
            m.r(&wire, &die, c.wire_ohm, "bond_copper")?;
            m.r(&node, &wire, 100., "bond_copper")?;
            if name != "vss" {
                m.c(&node, "pgnd", 0.2e-12, "lead_field")?;
            }
            for &(other, prior) in &side[..i] {
                let u = length / ((pin - other) as f64 * c.wire_pitch_mm * 1e-3);
                let mutual = scale * (u.asinh() - (1. + 1. / (u * u)).sqrt() + 1. / u);
                m.mutual(&format!("w{other}"), &wire, mutual, "bond_field")?;
                if pin == other + 1 {
                    m.c(&board(prior), &node, 0.05e-12, "lead_field")?;
                }
            }
        }
    }
    if c.epad {
        m.l("ep", 0.15e-9, "bond_field")?;
        m.r("epm", "0", 0.02, "bond_copper")?;
        m.r("pgnd", "epm", 20., "bond_copper")?;
    }
    Ok(())
}

pub(crate) fn measure(m: &mut Meter, c: &Case) -> Result<()> {
    wires(m, c)?;
    supply_ports(m)?;
    for pad in [
        "tk0", "ck0", "tk1", "ck1", "tk2", "ck2", "tk3", "ck3", "obs", "dat", "star",
    ] {
        let node = format!("d_{pad}");
        m.c(&node, "0", 0.3e-12, "pad_metal")?;
        m.port(&format!("esd_{pad}"), &node, "esd")?;
    }
    for (rail, pf) in [
        ("vcore", c.decap_core_pf),
        ("vpil", c.decap_pilot_pf),
        ("vio", 50.),
    ] {
        let node = format!("d_{rail}");
        let dc = format!("dcx_{rail}");
        m.r(&node, &dc, 1., "die_decap")?;
        m.c(&dc, "0", pf * 1e-12, "die_decap")?;
    }
    m.port("os", "d_vpil", "pilot")?;
    m.port("bu", "d_vpil", "pilot")?;
    m.port("boot", "d_star", "pilot")?;
    for k in 0..4 {
        m.port(&format!("act{k}"), &format!("d_tk{k}"), "pilot")?;
    }
    if c.launch == "oneshot" {
        m.source("en", "b_en", "pgnd", "enable")?;
        m.r("b_en", "en", 100., "enable")?;
    }
    m.port("am", "d_vcore", "core")?;
    for k in 0..4 {
        m.port(&format!("clk{k}"), &format!("d_ck{k}"), "core")?;
    }
    if c.crossbar {
        m.source("req", "ctl", "pgnd", "enable")?;
        m.port("drv", "d_vpil", "direction")?;
    }
    if c.aggressor {
        aggressor(m)?;
    }
    Ok(())
}

pub(crate) fn supply_ports(m: &mut Meter) -> Result<()> {
    m.port("ioa", "d_vio", "io_domain")?;
    m.port("cl_io", "d_vio", "rail_clamp")?;
    m.port("cl_core", "d_vcore", "rail_clamp")?;
    m.port("cl_pil", "d_vpil", "rail_clamp")
}

pub(crate) fn aggressor(m: &mut Meter) -> Result<()> {
    m.source("agg", "agg", "0", "aggressor_gate")?;
    m.port("aggi", "agg", "aggressor_gate")
}
