use super::*;
use std::collections::HashMap;

mod endurance;
mod lab_gate;
mod ledger;
mod records;
mod reversal;
mod waveform;

fn case() -> Value {
    json!({
        "tag":"lab","vdd":1.8,"freq_hz":1e6,"cycles":116,"enable_s":6e-6,"ramp_s":5e-6,
        "launch":"oneshot","reverse_s":1.0,"endurance_required":true,"stimulus":"all_zero",
        "tank":"four","coil":"rm8","coil_h":200e-6,"coil_loss":1.0,"corner":"TT",
        "coupling":0.95,"interwinding_pf":6.0,"board_pdn":false,"supply_ohm":0.15,
        "supply_h":20e-9,"bulk_esr_ohm":0.5,"bulk_f":47e-9,"vio_ohm":0.1,
        "star_ohm":1e6,"star_drive_ohm":0.0,"star_release_s":0.0,"trace_mm":10.0,
        "jumper":true,"board_trim_pf":[0.,0.,0.,0.],"drive":false,"drive_ohm":50.,
        "shunt_ohm":10.,"probes":[],"aggressor":false,"crossbar":false,"wire_mm":2.,
        "wire_pitch_mm":0.4,"wire_ohm":0.08,"epad":false,"decap_core_pf":100.,"decap_pilot_pf":50.
    })
}

type Data = HashMap<String, Vec<f64>>;

fn rails(data: &mut Data, words: &[metrology::Word]) {
    for bit in 0..18 {
        for polarity in 0..2 {
            let values = words
                .iter()
                .map(|word| {
                    let (x, a) = word[bit / 6];
                    if ((x << 4 | a) >> (5 - bit % 6)) & 1 == polarity {
                        1.8
                    } else {
                        0.
                    }
                })
                .collect();
            data.insert(format!("x0b{bit:02}c0z{polarity}h"), values);
        }
    }
}
