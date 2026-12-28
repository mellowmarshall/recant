#![doc = "Deterministic GF180MCU R4LAL-Q / R4LAL-Q2 batch ngspice 45.2 deck emitter."]

use std::fmt::Write;

use super::pdk::Gf180Pdk;
use super::ring::{emit_r4lal_ring, expected_word};
use super::spec::{DriveKind, R4lalSpec};
use super::waveforms::{append_ideal_clocks, append_pulse_pwl};
use super::{Gf180Error, MAX_DECK_BYTES};

#[doc = "Deterministic first-line circuit title shared between deck emission and log parsing."]
pub fn r4lal_title(spec: &R4lalSpec) -> String {
    let mv = (spec.vdd_v * 1000.0).round() as u32;
    let khz = (spec.freq_hz / 1000.0).round() as u32;
    let mode = match spec.drive {
        DriveKind::IdealFlatTop { .. } => "ideal",
        DriveKind::SingleBatterySplitDivider(_) => "tank",
    };
    format!(
        "gf180_r4lal {} {} {} {} {} {} {} {}",
        spec.name,
        spec.topology.id(),
        mode,
        spec.corner.lib_name(),
        mv,
        khz,
        spec.rings,
        spec.init_word
    )
}

#[doc = "Build a bounded, deterministic, zero-.ic GF180MCU R4LAL batch deck."]
pub fn build_r4lal_deck(spec: &R4lalSpec, pdk: &Gf180Pdk) -> Result<String, Gf180Error> {
    spec.validate()?;
    let syntax = spec.device_syntax()?;
    let period = 1.0 / spec.freq_hz;
    let tick = 0.25 * period;
    let mismatch = if spec.mc_seed.is_some() { 1 } else { 0 };
    let mut out = String::with_capacity(128 * 1024);

    let _ = writeln!(out, "* {}", r4lal_title(spec));
    let _ = writeln!(out, ".include {}", pdk.design.display());
    let _ = writeln!(out, ".param sw_stat_global=0 sw_stat_mismatch={mismatch}");
    let _ = writeln!(
        out,
        ".lib {} {}",
        pdk.models.display(),
        spec.corner.lib_name()
    );
    let _ = writeln!(out, ".temp {}", spec.temp_c);
    let _ = writeln!(
        out,
        ".option klu method=gear maxord=2 gmin=1e-14 reltol=2e-4 abstol=1e-13"
    );

    let ring = emit_r4lal_ring(
        spec.topology,
        syntax,
        spec.rings,
        spec.wire_cap_ff,
        spec.init_word,
        "data",
    );
    if ring.fet_count != spec.topology.fets_per_ring()
        || ring.nodes.len() != spec.topology.nodes_per_ring()
    {
        return Err(Gf180Error::InvalidParameter("ring topology count mismatch"));
    }

    let (t_stop, active_cycle_offset, pause_t_opt, rev_opt, split_cap_opt) = match spec.drive {
        DriveKind::IdealFlatTop {
            paired_skew_frac,
            reverse_at_cycle,
            pause_injection_na,
        } => {
            let pause_t = pause_injection_na.map(|_| 2.375 * period);
            let pause_dur = 50.0e-6;
            let _ = writeln!(
                out,
                "Vbat bat 0 PWL(0 0 {:.9e} {})",
                0.48 * tick,
                spec.vdd_v
            );
            out.push_str("Vam_v bat vdd 0\nVam_data bat data 0\n");
            let t_end = append_ideal_clocks(
                &mut out,
                spec,
                paired_skew_frac,
                reverse_at_cycle,
                pause_t,
                pause_dur,
            );
            let _ = writeln!(
                out,
                "Vld ld 0 PWL(0 0 {:.9e} {} {:.9e} {} {:.9e} 0)",
                0.48 * tick,
                spec.vdd_v,
                0.60 * tick,
                spec.vdd_v,
                0.76 * tick
            );
            let _ = writeln!(
                out,
                "Vldb ldb 0 PWL(0 0 {:.9e} 0 {:.9e} {})",
                0.60 * tick,
                0.76 * tick,
                spec.vdd_v
            );
            if let (Some(pt), Some(inj)) = (pause_t, pause_injection_na) {
                for nd in &ring.nodes {
                    let _ = writeln!(
                        out,
                        "Iinj_{nd} 0 {nd} PWL(0 0 {:.9e} 0 {:.9e} {inj}n {:.9e} {inj}n {:.9e} 0)",
                        pt + 1.0e-6,
                        pt + 1.01e-6,
                        pt + 49.0e-6,
                        pt + 49.01e-6
                    );
                }
            }
            (t_end, 0usize, pause_t, reverse_at_cycle, None)
        }
        DriveKind::SingleBatterySplitDivider(tank) => {
            let phases = spec.synthesize_tanks(tank)?;
            let ramp_end = period + 100.0e-9;
            let _ = writeln!(
                out,
                "Vbat bat 0 PWL(0 0 {period:.9e} 0 {ramp_end:.9e} {})",
                spec.vdd_v
            );
            out.push_str(
                "Vam_v bat vdd 0\nVam_sus bat vdd_sus 0\nVam_drv bat vdd_drv 0\nVam_data bat data 0\n",
            );
            let _ = writeln!(out, "Cstar vstar 0 {:.9e}", tank.split_cap_f);
            let _ = writeln!(out, "Ctop vstar bat {:.9e}", tank.split_cap_f);
            let _ = writeln!(out, "Rpu bat vstar {:.9e}", tank.split_res_ohm);
            let _ = writeln!(out, "Rpd vstar 0 {:.9e}", tank.split_res_ohm);
            let drv_m = (spec.rings / 128).max(1);
            let _ = writeln!(
                out,
                ".subckt gdrv out in vdd_d gnd\n\
                 Mp1 n1 in vdd_d vdd_d pmos_3p3 w=1.0u l=0.28u ad=0.48p as=0.48p pd=2.96u ps=2.96u m={drv_m}\n\
                 Mn1 n1 in gnd gnd nmos_3p3 w=0.5u l=0.28u ad=0.24p as=0.24p pd=1.96u ps=1.96u m={drv_m}\n\
                 Mp2 out n1 vdd_d vdd_d pmos_3p3 w=3.0u l=0.28u ad=1.44p as=1.44p pd=6.96u ps=6.96u m={drv_m}\n\
                 Mn2 out n1 gnd gnd nmos_3p3 w=1.5u l=0.28u ad=0.72p as=0.72p pd=3.96u ps=3.96u m={drv_m}\n\
                 .ends gdrv"
            );
            let dt_sh = (tank.shoulder_deg / 360.0) * period;
            let wn_s = tank.sustainer_wn_um;
            let wp_s = 2.0 * wn_s;
            for (k, ph) in phases.iter().enumerate() {
                let _ = writeln!(out, "Cpad_{k} p{k} 0 {:.9e}", tank.pad_cap_f);
                let _ = writeln!(out, "L1_{k} p{k} l1_{k} {:.9e}", ph.l1_h);
                let _ = writeln!(out, "R1_{k} l1_{k} m_{k} {:.9e}", ph.r1_ohm);
                if let Some(rp1) = ph.rp1_ohm {
                    let _ = writeln!(out, "Rp1_{k} p{k} m_{k} {rp1:.9e}");
                }
                if let Some(cp1) = ph.cpar1_f {
                    let _ = writeln!(out, "Cp1_{k} p{k} m_{k} {cp1:.9e}");
                }
                let _ = writeln!(out, "L3_{k} m_{k} l3_{k} {:.9e}", ph.l3_h);
                let _ = writeln!(out, "R3_{k} l3_{k} vstar {:.9e}", ph.r3_ohm);
                if let Some(rp3) = ph.rp3_ohm {
                    let _ = writeln!(out, "Rp3_{k} m_{k} vstar {rp3:.9e}");
                }
                let _ = writeln!(out, "C3_{k} m_{k} vstar {:.9e}", ph.c3t_f);
                let t_hi = ((k as f64) * 0.25 + 0.375).rem_euclid(1.0) * period;
                let t_lo = ((k as f64) * 0.25 + 0.875).rem_euclid(1.0) * period;
                let hi_c = if tank.shoulder_deg > 0.5 {
                    vec![
                        (t_hi - dt_sh).rem_euclid(period),
                        (t_hi + dt_sh).rem_euclid(period),
                    ]
                } else {
                    vec![t_hi]
                };
                let lo_c = if tank.shoulder_deg > 0.5 {
                    vec![
                        (t_lo - dt_sh).rem_euclid(period),
                        (t_lo + dt_sh).rem_euclid(period),
                    ]
                } else {
                    vec![t_lo]
                };
                append_pulse_pwl(
                    &mut out,
                    &format!("Vgp_in_{k}"),
                    &format!("gpin_{k}"),
                    &hi_c,
                    spec,
                    tank,
                    true,
                );
                append_pulse_pwl(
                    &mut out,
                    &format!("Vgn_in_{k}"),
                    &format!("gnin_{k}"),
                    &lo_c,
                    spec,
                    tank,
                    false,
                );
                let _ = writeln!(out, "Xgdp_{k} gp_{k} gpin_{k} vdd_drv 0 gdrv");
                let _ = writeln!(out, "Xgdn_{k} gn_{k} gnin_{k} vdd_drv 0 gdrv");
                let _ = writeln!(
                    out,
                    "Msusp_{k} p{k} gp_{k} vdd_sus vdd_sus pmos_3p3 w={wp_s}u l=0.28u ad={:.6}p as={:.6}p pd={:.6}u ps={:.6}u",
                    wp_s * 0.48,
                    wp_s * 0.48,
                    2.0 * (wp_s + 0.48),
                    2.0 * (wp_s + 0.48)
                );
                let _ = writeln!(
                    out,
                    "Msusn_{k} p{k} gn_{k} 0 0 nmos_3p3 w={wn_s}u l=0.28u ad={:.6}p as={:.6}p pd={:.6}u ps={:.6}u",
                    wn_s * 0.48,
                    wn_s * 0.48,
                    2.0 * (wn_s + 0.48),
                    2.0 * (wn_s + 0.48)
                );
            }
            let _ = writeln!(
                out,
                "Vld ld 0 PWL(0 0 {period:.9e} 0 {:.9e} {} {:.9e} {} {:.9e} 0)",
                period + 100e-9,
                spec.vdd_v,
                period + 140e-9,
                spec.vdd_v,
                period + 180e-9
            );
            let _ = writeln!(
                out,
                "Vldb ldb 0 PWL(0 0 {:.9e} 0 {:.9e} {})",
                period + 140e-9,
                period + 180e-9,
                spec.vdd_v
            );
            (
                (spec.total_cycles as f64) * period,
                1usize,
                None,
                None,
                Some(tank.split_cap_f),
            )
        }
    };

    out.push_str(&ring.lines);

    let t_a = (spec.measure_start_cycle as f64) * period
        + if pause_t_opt.is_some() { 50.0e-6 } else { 0.0 };
    let t_b = (spec.measure_end_cycle as f64) * period
        + if pause_t_opt.is_some() { 50.0e-6 } else { 0.0 };
    let step = if pause_t_opt.is_some() {
        10.0e-9
    } else {
        (4.0e-9 / (spec.freq_hz / 1.0e6)).clamp(1.0e-9, 5.0e-9)
    };
    let max_step = if pause_t_opt.is_some() { 50.0e-9 } else { step };

    out.push_str(".control\nset noaskquit\nset num_threads=1\nset numdgt=15\n");
    if let Some(seed) = spec.mc_seed {
        let _ = writeln!(out, "set rndseed={seed}\nmc_source");
    }
    let _ = writeln!(out, "tran {step:.9e} {t_stop:.9e} 0 {max_step:.9e}");
    out.push_str("let r4_stop = time[length(time)-1]\nprint r4_stop\n");
    if split_cap_opt.is_some() {
        out.push_str(
            "let p_bat = -v(bat) * i(vbat)\n\
             let p_sus = v(bat) * i(vam_sus)\n\
             let p_drv = v(bat) * i(vam_drv)\n\
             let p_vdd = v(bat) * i(vam_v)\n",
        );
        let _ = writeln!(
            out,
            "meas tran r4_bat_e integ p_bat from={t_a:.9e} to={t_b:.9e}"
        );
        let _ = writeln!(
            out,
            "meas tran r4_sus_e integ p_sus from={t_a:.9e} to={t_b:.9e}"
        );
        let _ = writeln!(
            out,
            "meas tran r4_drv_e integ p_drv from={t_a:.9e} to={t_b:.9e}"
        );
        let _ = writeln!(
            out,
            "meas tran r4_vdd_e integ p_vdd from={t_a:.9e} to={t_b:.9e}"
        );
        let _ = writeln!(out, "meas tran r4_star_a find v(vstar) at={t_a:.9e}");
        let _ = writeln!(out, "meas tran r4_star_b find v(vstar) at={t_b:.9e}");
    } else {
        out.push_str(
            "let p_bat = -v(bat)*i(vbat) - v(p0)*i(vp0) - v(p1)*i(vp1) - v(p2)*i(vp2) - v(p3)*i(vp3)\n",
        );
        let _ = writeln!(
            out,
            "meas tran r4_bat_e integ p_bat from={t_a:.9e} to={t_b:.9e}"
        );
    }
    for k in 0..4 {
        let _ = writeln!(
            out,
            "meas tran r4_p{k}_min min v(p{k}) from={t_a:.9e} to={t_b:.9e}"
        );
        let _ = writeln!(
            out,
            "meas tran r4_p{k}_max max v(p{k}) from={t_a:.9e} to={t_b:.9e}"
        );
    }

    let mut check_cycles = vec![spec.measure_start_cycle];
    if spec.measure_start_cycle + 1 < spec.measure_end_cycle {
        check_cycles.push(spec.measure_start_cycle + 1);
    }
    if spec.measure_end_cycle - 1 > *check_cycles.last().unwrap_or(&0) {
        check_cycles.push(spec.measure_end_cycle - 1);
    }

    out.push_str("let r4_err_max = 0\n");
    let mut n_checks = 0usize;
    let t_shift = if pause_t_opt.is_some() { 50.0e-6 } else { 0.0 };
    let rev_limit = rev_opt.map(|r| (r as f64) * period - 50.0e-9);
    for &cyc in &check_cycles {
        let active_cyc = cyc.saturating_sub(active_cycle_offset);
        for pair in &ring.pairs {
            let w = expected_word(spec.init_word, active_cyc, pair.stage, spec.topology);
            let active = pair.is_active(w, spec.topology);
            for (dt_ticks, is_hi) in [(1.5, true), (3.5, false)] {
                let ts = ((cyc * 4 + pair.stage) as f64 + dt_ticks) * tick + t_shift;
                if ts > t_stop - 2.0 * step {
                    continue;
                }
                if let Some(lim) = rev_limit
                    && ts > lim
                {
                    continue;
                }
                for (pol, nd) in [(false, &pair.high), (true, &pair.low)] {
                    let target = if (active && is_hi) ^ pol {
                        spec.vdd_v
                    } else {
                        0.0
                    };
                    n_checks += 1;
                    let _ = writeln!(
                        out,
                        "meas tran _s find v({nd}) at={ts:.9e}\nlet _d = abs(_s - {target:.6})\nlet r4_err_max = 0.5*(r4_err_max + _d + abs(r4_err_max - _d))"
                    );
                }
            }
        }
    }
    let _ = writeln!(
        out,
        "let r4_checks = {n_checks}\nprint r4_err_max r4_checks"
    );

    if let Some(rev) = rev_opt {
        out.push_str("let r4_rev_err = 0\n");
        let trev = (rev as f64) * period;
        for dt_f in [0.375, 0.875, 1.375] {
            let tf = trev - dt_f * period;
            let tb = trev + dt_f * period;
            if tf > 0.5 * period && tb < t_stop - 2.0 * step {
                for nd in &ring.nodes {
                    let _ = writeln!(
                        out,
                        "meas tran _vf find v({nd}) at={tf:.9e}\nmeas tran _vb find v({nd}) at={tb:.9e}\nlet _dr = abs(_vb - _vf)\nlet r4_rev_err = 0.5*(r4_rev_err + _dr + abs(r4_rev_err - _dr))"
                    );
                }
            }
        }
        out.push_str("print r4_rev_err\n");
    }

    if let Some(pt) = pause_t_opt {
        out.push_str("let r4_pause_drift = 0\n");
        for nd in &ring.nodes {
            let _ = writeln!(
                out,
                "meas tran _v0 find v({nd}) at={:.9e}\nmeas tran _v1 find v({nd}) at={:.9e}\nlet _dp = abs(_v1 - _v0)\nlet r4_pause_drift = 0.5*(r4_pause_drift + _dp + abs(r4_pause_drift - _dp))",
                pt + 0.5e-6,
                pt + 48.5e-6
            );
        }
        out.push_str("print r4_pause_drift\n");
    }

    out.push_str("quit\n.endc\n.end\n");
    if out.len() > MAX_DECK_BYTES {
        return Err(Gf180Error::DeckTooLarge);
    }
    Ok(out)
}
