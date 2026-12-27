use std::fmt::Write;

use super::{LinkFabric, LinkSignoffError, LinkSpec, MAX_DECK_BYTES};

pub(super) fn title(s: &LinkSpec) -> String {
    let mut title = format!(
        "spatial_links {} {} {}",
        s.fabric.key(),
        s.segments,
        s.sim_cycles
    );
    for value in [
        s.length_mm,
        s.r_ohm_per_mm,
        s.l_h_per_mm,
        s.c_f_per_mm,
        s.driver_ohm,
        s.load_f,
        s.termination_ohm,
        s.modulator_f,
        s.loss_db_per_mm,
        s.vdd_v,
        s.period_s,
        s.rise_time_s,
    ] {
        let _ = write!(title, " {value:e}");
    }
    title
}

#[derive(Default)]
struct Circuit {
    net: String,
    storage: String,
}

impl Circuit {
    fn capacitor(&mut self, node: &str, farads: f64) {
        let _ = writeln!(self.net, "C{node} {node} 0 {farads:e}");
        let _ = writeln!(
            self.storage,
            "let stored = stored + 0.5 * {farads:e} * v({node})^2"
        );
    }

    fn drive(&mut self, s: &LinkSpec, leg: &str, start: f64, stop: f64) {
        let rise = s.rise_time_s;
        let period = s.period_s;
        let hold = period * 0.5 - rise;
        let _ = writeln!(
            self.net,
            "V{leg} {leg} 0 PULSE({start:e} {stop:e} 0 {rise:e} {rise:e} {hold:e} {period:e})"
        );
        let _ = writeln!(self.net, "Rdrv{leg} {leg} {leg}0 {:e}", s.driver_ohm);
    }

    fn line(&mut self, s: &LinkSpec, leg: &str) {
        let dx = s.length_mm / s.segments as f64;
        let r = s.r_ohm_per_mm * dx;
        let l = s.l_h_per_mm * dx;
        let c = s.c_f_per_mm * dx;
        self.capacitor(&format!("{leg}0"), c * 0.5);
        for k in 1..=s.segments {
            let prev = format!("{leg}{}", k - 1);
            let node = format!("{leg}{k}");
            let dest = if s.fabric == LinkFabric::Wire {
                node.clone()
            } else {
                let _ = writeln!(self.net, "L{node} l{node} {node} {l:e}");
                let _ = writeln!(
                    self.storage,
                    "let stored = stored + 0.5 * {l:e} * i(l{node})^2"
                );
                format!("l{node}")
            };
            let _ = writeln!(self.net, "R{node} {prev} {dest} {r:e}");
            let shunt = if k == s.segments {
                c * 0.5 + s.load_f
            } else {
                c
            };
            self.capacitor(&node, shunt);
        }
    }

    fn electrical(&mut self, s: &LinkSpec) -> f64 {
        self.line(s, "tx");
        let n = s.segments;
        if s.fabric == LinkFabric::SerDes {
            self.drive(s, "inv", s.vdd_v, 0.0);
            self.line(s, "inv");
            let _ = writeln!(self.net, "Rterm tx{n} inv{n} {:e}", s.termination_ohm);
            let _ = writeln!(self.net, "Esense rx 0 tx{n} inv{n} 1");
            0.0
        } else {
            let _ = writeln!(self.net, "Esense rx 0 tx{n} 0 1");
            0.5 * s.vdd_v
        }
    }

    fn optical(&mut self, s: &LinkSpec) -> f64 {
        const RESPONSIVITY: f64 = 0.8;
        const R_LOAD: f64 = 2000.0;
        const FEEDBACK: f64 = 3000.0;
        const GM: f64 = 0.01;
        self.capacitor("tx0", s.modulator_f);
        let _ = writeln!(self.net, "Elaunch src 0 tx0 0 {:e}", 2.0 * s.optical_gain());
        self.net.push_str("Rlaunch src opt 50\n");
        let _ = writeln!(self.net, "Tguide opt 0 light 0 Z0=50 TD={:e}", s.flight_s());
        self.net.push_str("Rmatch light 0 50\n");
        let _ = writeln!(self.net, "Gphoto pd 0 light 0 {RESPONSIVITY:e}");
        let _ = writeln!(self.net, "Vbias rail 0 {:e}", s.vdd_v);
        let _ = writeln!(self.net, "Rpull rail rx {R_LOAD:e}");
        let _ = writeln!(self.net, "Gtia rx 0 pd 0 {GM:e}");
        let _ = writeln!(self.net, "Rfeedback rx pd {FEEDBACK:e}");
        self.capacitor("pd", 6e-15);
        self.capacitor("rx", s.load_f);
        let i_mid = 0.5 * s.vdd_v * s.optical_gain() * RESPONSIVITY;
        (s.vdd_v + R_LOAD * (GM * FEEDBACK - 1.0) * i_mid) / (1.0 + GM * R_LOAD)
    }
}

fn power(s: &LinkSpec) -> String {
    let current = match s.fabric {
        LinkFabric::Wire | LinkFabric::HybridBond => {
            return "let amps = abs(i(vtx))\nlet watts = -v(tx) * i(vtx)\n".into();
        }
        LinkFabric::SerDes => "0.5 * (abs(i(vtx)) - i(vtx) + abs(i(vinv)) - i(vinv))",
        LinkFabric::Wdm => "0.5 * (abs(i(vtx)) - i(vtx)) - i(vbias)",
    };
    format!("let amps = {current}\nlet watts = {:e} * amps\n", s.vdd_v)
}

#[doc = "Emit a self-contained batch deck. The matched optical delay line carries power encoded as voltage. Its source and termination are outside the electrical driver and receiver energy boundary."]
pub fn build_deck(s: &LinkSpec) -> Result<String, LinkSignoffError> {
    let (from, to) = s.window_s()?;
    let mut circuit = Circuit::default();
    circuit.drive(s, "tx", 0.0, s.vdd_v);
    let threshold = if s.fabric == LinkFabric::Wdm {
        circuit.optical(s)
    } else {
        circuit.electrical(s)
    };
    let step = s.period_s / 1024.0;
    let mut out = format!("{}\n{}", title(s), circuit.net);
    out.push_str(".options reltol=1e-6 abstol=1e-14 vntol=1e-9\n");
    let _ = writeln!(out, ".tran {step:e} {to:e} 0 {step:e}");
    let _ = writeln!(
        out,
        ".meas tran sl_delay TRIG v(tx) VAL={:e} TD={from:e} RISE=1",
        s.vdd_v * 0.5
    );
    let _ = writeln!(out, "+ TARG v(rx) VAL={threshold:e} TD={from:e} RISE=1");
    out.push_str(".control\nset num_threads=1\nset numdgt=15\nrun\nlet stored = 0 * time\n");
    out.push_str(&circuit.storage);
    out.push_str(&power(s));
    for (key, op) in [
        ("energy", "integ watts"),
        ("peak", "max amps"),
        ("rms", "rms amps"),
    ] {
        let _ = writeln!(out, "meas tran sl_{key} {op} from={from:e} to={to:e}");
    }
    let _ = writeln!(out, "meas tran sl_start find stored at={from:e}");
    out.push_str("let sl_end = stored[length(time)-1]\nprint sl_end\n");
    for k in 0..2 {
        let high = from + (k as f64 + 0.25) * s.period_s + 0.5 * s.rise_time_s;
        let low = high + 0.5 * s.period_s;
        let _ = writeln!(out, "meas tran sl_high{k} find v(rx) at={high:e}");
        let _ = writeln!(out, "meas tran sl_low{k} find v(rx) at={low:e}");
    }
    out.push_str("let sl_stop = time[length(time)-1]\nprint sl_stop\nquit\n.endc\n.end\n");
    if out.len() > MAX_DECK_BYTES {
        return Err(LinkSignoffError::DeckTooLarge);
    }
    Ok(out)
}
