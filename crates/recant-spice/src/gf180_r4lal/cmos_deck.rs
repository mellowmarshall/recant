#![doc = "Deterministic GF180MCU matched two-Fredkin pipelined static CMOS batch deck emitter."]

use std::fmt::Write;

use super::pdk::Gf180Pdk;
use super::ring::{emit_cmos_control, swap_a, swap_b, unpack_word};
use super::spec::CmosControlSpec;
use super::{Gf180Error, MAX_DECK_BYTES};

#[doc = "Deterministic first-line circuit title for the matched two-Fredkin CMOS control."]
pub fn cmos_title(spec: &CmosControlSpec) -> String {
    let mv = (spec.vdd_v * 1000.0).round() as u32;
    let khz = (spec.freq_hz / 1000.0).round() as u32;
    format!(
        "gf180_cmos {} {} {} {}",
        spec.name,
        spec.corner.lib_name(),
        mv,
        khz
    )
}

#[doc = "Build a bounded deterministic GF180MCU matched two-Fredkin pipelined static CMOS control deck."]
pub fn build_cmos_deck(spec: &CmosControlSpec, pdk: &Gf180Pdk) -> Result<String, Gf180Error> {
    spec.validate()?;
    let period = 1.0 / spec.freq_hz;
    let mut out = String::with_capacity(32 * 1024);

    let _ = writeln!(out, "* {}", cmos_title(spec));
    let _ = writeln!(out, ".include {}", pdk.design.display());
    let _ = writeln!(out, ".param sw_stat_global=0 sw_stat_mismatch=0");
    let _ = writeln!(
        out,
        ".lib {} {}",
        pdk.models.display(),
        spec.corner.lib_name()
    );
    let _ = writeln!(out, ".temp {}", spec.temp_c);
    let _ = writeln!(
        out,
        ".option klu method=gear maxord=2 gmin=1e-14 reltol=1e-4 abstol=1e-14"
    );
    let t_ramp = 0.04 * period;
    let t_ld_off = 0.68 * period;
    let t_ld_done = 0.69 * period;
    let t_clk_rise = 0.50 * period;
    let tr = (2.0e-9 / (spec.freq_hz / 1.0e6)).clamp(0.5e-9, 2.0e-9);
    let pw = 0.50 * period - tr;
    let _ = writeln!(out, "Vvdd vdd 0 PWL(0 0 {t_ramp:.9e} {})", spec.vdd_v);
    let _ = writeln!(
        out,
        "Vck ref 0 PULSE(0 {} {t_clk_rise:.9e} {tr:.9e} {tr:.9e} {pw:.9e} {period:.9e})",
        spec.vdd_v
    );
    let _ = writeln!(
        out,
        "Vld ld 0 PWL(0 0 {t_ramp:.9e} {} {t_ld_off:.9e} {} {t_ld_done:.9e} 0)",
        spec.vdd_v, spec.vdd_v
    );
    let _ = writeln!(
        out,
        "Vldb ldb 0 PWL(0 0 {t_ld_off:.9e} 0 {t_ld_done:.9e} {})",
        spec.vdd_v
    );

    let (body, _fets, qa, qb) = emit_cmos_control(spec.wire_cap_ff, 5);
    out.push_str(&body);

    let t_a = 2.25 * period;
    let t_b = 11.25 * period;
    let t_stop = 14.0 * period;
    let step = (2.0e-9 / (spec.freq_hz / 1.0e6)).clamp(0.5e-9, 2.0e-9);
    out.push_str(".control\nset noaskquit\nset num_threads=1\nset numdgt=15\n");
    let _ = writeln!(out, "tran {step:.9e} {t_stop:.9e} 0 {step:.9e}");
    out.push_str("let cm_stop = time[length(time)-1]\nprint cm_stop\n");
    out.push_str("let p_vdd = -v(vdd) * i(vvdd)\nlet p_ck = -v(ref) * i(vck)\n");
    let _ = writeln!(
        out,
        "meas tran cm_vdd_e integ p_vdd from={t_a:.9e} to={t_b:.9e}"
    );
    let _ = writeln!(
        out,
        "meas tran cm_ck_e integ p_ck from={t_a:.9e} to={t_b:.9e}"
    );
    out.push_str("let cm_err_max = 0\n");
    let mut w_a = unpack_word(5);
    let mut w_b = swap_a(swap_b(swap_a(w_a)));
    for cyc in 0..13usize {
        if (2..11).contains(&cyc) {
            let ts = (cyc as f64 + 0.85) * period;
            for b in 0..3 {
                let ta = if w_a[b] == 1 { spec.vdd_v } else { 0.0 };
                let tb = if w_b[b] == 1 { spec.vdd_v } else { 0.0 };
                let _ = writeln!(
                    out,
                    "meas tran _sa find v({}) at={ts:.9e}\nlet _da = abs(_sa - {ta:.6})\nlet cm_err_max = 0.5*(cm_err_max + _da + abs(cm_err_max - _da))",
                    qa[b]
                );
                let _ = writeln!(
                    out,
                    "meas tran _sb find v({}) at={ts:.9e}\nlet _db = abs(_sb - {tb:.6})\nlet cm_err_max = 0.5*(cm_err_max + _db + abs(cm_err_max - _db))",
                    qb[b]
                );
            }
        }
        let next_a = swap_b(w_b);
        let next_b = swap_a(w_a);
        w_a = next_a;
        w_b = next_b;
    }
    out.push_str("print cm_err_max\nquit\n.endc\n.end\n");
    if out.len() > MAX_DECK_BYTES {
        return Err(Gf180Error::DeckTooLarge);
    }
    Ok(out)
}
