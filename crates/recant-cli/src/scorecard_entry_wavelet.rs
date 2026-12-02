use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;
use recant_baseline::suite::dsp::{LEN, SIGNAL, wavelet_d4};

pub(crate) const SLICES: [(&str, u32); 1] = [("x.0", LEN as u32)];

pub(crate) fn profile_wavelet(call: &mut Call<'_>) -> Result<Totals, String> {
    let w = call
        .lifted
        .memory
        .as_ref()
        .ok_or("whole D4 entry has no wrapped data memory")?;
    let [signal] = w.memory.arrays.as_slice() else {
        return Err("whole D4 entry must have one data array".into());
    };
    if signal.param != SLICES[0].0
        || !signal.slice
        || signal.len() as usize != LEN
        || signal.width != 32
        || w.memory.words.len() != LEN
        || w.memory.words.iter().any(|word| !word.stored)
    {
        return Err("whole D4 entry must replace all 64 signal words".into());
    }
    let start = w.module.vars.len() + signal.base as usize;
    let mut store = vec![LEN as u32];
    store.extend(SIGNAL.map(|sample| i32::from(sample) as u32));
    let an = call.run(store, "on the Baseline A D4 signal")?;
    let mut expected = Vec::new();
    wavelet_d4(&mut |word| expected.push(word));
    if expected.len() != LEN {
        return Err("Baseline A must emit one D4 coefficient per sample".into());
    }
    let half = LEN / 2;
    let interleaved: Vec<_> = expected[..half]
        .iter()
        .zip(&expected[half..])
        .flat_map(|(&s, &d)| [s, d])
        .collect();
    for (name, level) in [("R-MIR", &an.profile.rmir), ("PISA-T", &an.profile.pisa)] {
        let words = outcome_words(&level.outcome).ok_or("whole D4 entry stopped")?;
        if words.get(start..start + LEN) != Some(interleaved.as_slice()) {
            return Err(format!("{name} D4 output differs from Baseline A"));
        }
    }
    let mut totals = Totals::new(
        EntryShape::Slice {
            capacity: LEN as u32,
        },
        vec![LEN],
        Some(LEN),
    );
    totals.add(an);
    Ok(totals)
}
