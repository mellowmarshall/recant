use crate::{
    Result, Run,
    ledger::Ledger,
    parity::{Parity, loads},
    reference::Reference,
    shooting::Orbit,
};

fn ledger(e: &Ledger, reference: bool) -> String {
    let terminal = |v: f64| {
        if reference {
            "null".to_owned()
        } else {
            v.to_string()
        }
    };
    let [on, off, large] = e.channel;
    format!(
        r#"{{"core":{},"battery":{},"channel":{},"adiabatic":{on},"leakage":{off},"nonadiabatic":{large},"weak":{},"weak_reverse":{},"junction":{},"mos_charge_work":{},"capacitor_work":{},"tree":{},"pilot":{},"coil":{},"storage":{},"supplied":{},"recovered":{},"recovery_pct":{},"network_residual_pct":{},"channel_gap_pct":{}}}"#,
        e.core,
        e.battery,
        e.conduction(),
        e.weak,
        e.reverse,
        terminal(e.junction),
        terminal(e.mos_work),
        terminal(e.cap_work),
        e.tree,
        e.pilot,
        e.coil,
        e.storage,
        e.supplied,
        e.recovered,
        e.recovery(),
        e.network(),
        100. * (1. - e.conduction() / e.core)
    )
}

pub fn json(
    o: &Run,
    r: &Orbit,
    setup: f64,
    solve: f64,
    bits: usize,
    gold: Option<(&Reference, &Parity)>,
) -> String {
    let c = &o.cell;
    let live = if let Some((g, p)) = gold {
        let physical = if o.expanded || o.kind == "asap7" {
            c.copies
        } else {
            1
        };
        format!(
            r#","spice_instances":{},"spice_cycles":{},"spice_s":{},"spice_period_s":{},"spice_closure_v":{},"spice_bits":{},"spice_bit_errors":0,"spice_ledger_j":{},"core_err_pct":{},"battery_err_pct":{},"channel_err_pct":{},"gap_delta_pct":{},"recovery_err_pct":{},"spice_phase_diff_deg":{},"spice_quad_phase_err_deg":{},"waveform_max_mv":{},"period_err_pct":{},"ledger_residual_pct":{}"#,
            physical * c.mos.len(),
            o.cycles,
            g.elapsed,
            g.period,
            g.closure,
            bits + g.extra_bits,
            ledger(&g.ledger, o.corner.is_none()),
            p.core_pct,
            p.battery_pct,
            p.channel_pct,
            p.gap_delta_pct,
            p.recovery_pct,
            p.spice_phase_diff_deg,
            p.spice_quad_phase_err_deg,
            p.peak_mv,
            p.period_pct,
            p.residual_pct
        )
    } else {
        String::new()
    };
    format!(
        r#"{{"circuit":"{}","tank":{},"trough_v":{},"copies":{},"physical_mos":{},"solved_mos":{},"unknowns":{},"factor_nnz":{},"steps":{},"orbit":{},"shots":{},"newton":{},"closure_v":{},"period_s":{},"bits":{bits},"bit_errors":0,"setup_s":{setup},"solve_s":{solve},"ledger_j":{},"quad_phase_err_deg":{},"tellegen_pct":{}{live}}}"#,
        o.kind,
        c.tank.is_some(),
        c.low,
        c.copies,
        c.mos.len() * c.copies,
        c.mos.len(),
        c.names.len() - if c.tank.is_some() { 4 } else { 12 },
        r.fill,
        o.steps,
        c.orbit,
        r.shots,
        r.iterations,
        r.closure,
        r.period,
        ledger(&r.ledger, false),
        r.quad_phase_err_deg,
        r.ledger.tellegen()
    )
}

pub fn asta(o: &Run, r: &Orbit, p: &Parity) -> Result<String> {
    let c = &o.cell;
    if c.tile_count != 1 || !c.memory.is_empty() {
        return Err("only a single Fredkin cell has a phase-stage mapping".into());
    }
    encode(o, r.period, loads(c, r), &r.ledger, r.quad_phase_err_deg, p)
}

fn encode(
    o: &Run,
    period: f64,
    caps: [f64; 4],
    ledger: &Ledger,
    quad_phase_err_deg: f64,
    p: &Parity,
) -> Result<String> {
    let c = &o.cell;
    if caps.iter().any(|&v| v <= 0. || !v.is_finite()) {
        return Err("invalid phase capacitance".into());
    }
    let cap = (caps.iter().map(|v| v * v).sum::<f64>() / 4.).sqrt();
    let [on, off, large] = ledger.channel.map(|v| v / (4. * c.copies as f64));
    let ramp = period / 2.;
    let resistance = on * ramp / (2. * (cap * c.vdd).powi(2));
    if !(resistance > 0. && resistance.is_finite()) {
        return Err("invalid on resistance".into());
    }
    let pdk = if o.kind == "asap7" { "asap7" } else { "gf180" };
    Ok(format!(
        r#"{{"schema_version":"recant.asta_char.v1","pdk":"{pdk}","corner":"TT","temp_c":27,"vdd_v":{},"f_clk_hz":{},"t_ramp_s":{ramp},"waveform":"sine","scope":"per_phase_stage","phase_err_basis":"maximum absolute deviation of adjacent settled clock fundamentals from 90 degrees","cells":[{{"name":"q2_fredkin","r_on_ohm":{resistance},"sine_r_on_ohm":{},"c_eff_f":{cap},"e_adiab_j":{on},"e_leak_j":{off},"e_nonadiab_j":{large},"phase_err_deg":{quad_phase_err_deg},"spice_phase_diff_deg":{},"spice_ref_err_pct":{},"ledger_residual_pct":{}}}]}}"#,
        c.vdd,
        1. / period,
        resistance * 8. / std::f64::consts::PI.powi(2),
        p.spice_phase_diff_deg,
        p.core_pct.abs().max(p.battery_pct.abs()),
        p.residual_pct
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_netlist::asta_ingest::{Engine1Scope, lib_from_engine1_json};

    fn fredkin_192() -> Ledger {
        Ledger {
            core: 1.8559754187802868e-14,
            battery: 1.85618804374792e-14,
            channel: [
                1.8461912169606326e-14,
                1.1030121306866447e-17,
                7.431261058802699e-17,
            ],
            junction: 5.59103902637386e-18,
            mos_work: 5.270162822783846e-18,
            cap_work: 1.6380850480699713e-18,
            tree: 2.1262496763173784e-18,
            supplied: 5.297107930580891e-13,
            recovered: 5.111546845164114e-13,
            ..Ledger::default()
        }
    }

    #[test]
    fn tellegen_rejects_missing_terminal_work_and_channel_mismatch() {
        let e = fredkin_192();
        e.validate().unwrap();
        let mut broken = e.clone();
        broken.mos_work = 0.;
        assert!(broken.validate().is_err());
        broken = e.clone();
        broken.channel[0] *= 2.;
        assert!(broken.validate().is_err());
        broken = e;
        broken.storage = f64::NAN;
        assert!(broken.validate().is_err());
    }

    #[test]
    fn balanced_but_negative_dissipation_is_invalid() {
        let e = fredkin_192();
        let mut broken = e.clone();
        broken.mos_work += 2. * broken.junction;
        broken.junction = -broken.junction;
        assert!(broken.tellegen().abs() < 0.01);
        assert!(broken.validate().is_err());
        for i in 0..3 {
            let mut broken = e.clone();
            broken.mos_work += 2. * broken.channel[i];
            broken.channel[i] = -broken.channel[i];
            assert!(broken.tellegen().abs() < 0.01);
            assert!(broken.validate().is_err());
        }
    }

    #[test]
    fn measured_fredkin_round_trip_into_asta() {
        let o = crate::parse([".", "fredkin"].map(String::from).into_iter()).unwrap();
        let e = fredkin_192();
        let parity = Parity {
            spice_quad_phase_err_deg: 1.3364311089442133e-5,
            spice_phase_diff_deg: 0.000031916871243833396,
            core_pct: -0.14572891757992368,
            battery_pct: -0.14575861806473966,
            residual_pct: 0.1859253351114476,
            channel_pct: -0.1859253351114476,
            gap_delta_pct: 0.040244170887593356,
            recovery_pct: 0.00582881566111304,
            peak_mv: 0.16178301401074957,
            period_pct: 0.,
        };
        let skew = 1.3480629277600366e-5;
        let payload = encode(
            &o,
            1e-6,
            [
                7.782802967633409e-14,
                6.342567642379568e-14,
                7.78280296532103e-14,
                6.342567638904047e-14,
            ],
            &e,
            skew,
            &parity,
        )
        .unwrap();
        let (_, data) = lib_from_engine1_json(&payload).unwrap();
        assert_eq!(data.scope, Engine1Scope::PerPhaseStage);
        assert_eq!(data.cells[0].e_adiab_j * 4., e.channel[0]);
        assert_eq!(data.cells[0].name, "q2_fredkin");
        assert_eq!(data.cells[0].phase_err_deg, skew);
        assert_ne!(data.cells[0].phase_err_deg, parity.spice_phase_diff_deg);
        assert_eq!(data.cells[0].spice_ref_err_pct, parity.battery_pct.abs());
    }
}
