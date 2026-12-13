use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;
use recant_baseline::suite::dsp::{FIR_TAPS, LEN, SIGNAL, fir};

pub(crate) const SLICES: [(&str, u32); 3] = [
    ("taps.0", FIR_TAPS.len() as u32),
    ("x.0", LEN as u32),
    ("y.0", LEN as u32),
];

pub(crate) fn profile_fir(call: &mut Call<'_>) -> Result<Totals, String> {
    let w = call
        .lifted
        .memory
        .as_ref()
        .ok_or("whole FIR entry has no wrapped data memory")?;
    let [taps, x, y] = w.memory.arrays.as_slice() else {
        return Err("whole FIR entry must have three data arrays".into());
    };
    let shape = |a: &recant_lift::memory::Array| (a.param.clone(), a.len(), a.width, a.slice);
    let want = [("taps.0", 16, 16), ("x.0", 64, 16), ("y.0", 64, 16)]
        .map(|(p, n, w)| (p.to_string(), n, w, true));
    if [shape(taps), shape(x), shape(y)] != want || y.history.is_none() {
        return Err("whole FIR entry must store its 64 outputs through a store loop".into());
    }
    let half = |s: &i16| u32::from(*s as u16);
    let mut store = vec![FIR_TAPS.len() as u32, LEN as u32, LEN as u32];
    store.extend(FIR_TAPS.iter().map(half));
    store.extend(SIGNAL.iter().map(half));
    store.extend([0; LEN]);
    let an = call.run(store, "on the Baseline A taps and signal")?;
    let mut expected = Vec::new();
    fir(&mut |word| expected.extend([word & 0xffff, word >> 16]));
    if expected.len() != LEN {
        return Err("Baseline A must emit one FIR output per sample".into());
    }
    let start = w.module.vars.len() + y.base as usize;
    for (name, level) in [("R-MIR", &an.profile.rmir), ("PISA-T", &an.profile.pisa)] {
        let words = outcome_words(&level.outcome).ok_or("whole FIR entry stopped")?;
        if words.get(start..start + LEN) != Some(expected.as_slice()) {
            return Err(format!("{name} FIR output differs from Baseline A"));
        }
    }
    let mut totals = Totals::new(
        EntryShape::Slice {
            capacity: LEN as u32,
        },
        vec![FIR_TAPS.len(), LEN],
        None,
    );
    totals.add(an);
    Ok(totals)
}
