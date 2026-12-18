use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;
use recant_baseline::suite::dsp::{SIGNAL, xcorr};

const X_LEN: usize = 32;
const Y_START: usize = 9;
const Y_LEN: usize = 16;
const OUT_LEN: usize = X_LEN + Y_LEN - 1;
const OUT_WORDS: usize = OUT_LEN * 2;

pub(crate) const SLICES: [(&str, u32); 3] = [
    ("x.0", X_LEN as u32),
    ("y.0", Y_LEN as u32),
    ("out.0", OUT_LEN as u32),
];

pub(crate) fn profile_xcorr(call: &mut Call<'_>) -> Result<Totals, String> {
    let w = call
        .lifted
        .memory
        .as_ref()
        .ok_or("whole xcorr entry has no wrapped data memory")?;
    let [x, y, out] = w.memory.arrays.as_slice() else {
        return Err("whole xcorr entry must have three data arrays".into());
    };
    let shape = |a: &recant_lift::memory::Array| (a.param.clone(), a.len(), a.width, a.slice);
    let want = [
        ("x.0", X_LEN as u32, 16),
        ("y.0", Y_LEN as u32, 16),
        ("out.0", OUT_WORDS as u32, 32),
    ]
    .map(|(p, n, w)| (p.to_string(), n, w, true));
    if [shape(x), shape(y), shape(out)] != want || out.history.is_none() {
        return Err("whole xcorr entry must store its 47 i64 lags through a store loop".into());
    }
    let half = |s: &i16| u32::from(*s as u16);
    let mut store = vec![X_LEN as u32, Y_LEN as u32, OUT_LEN as u32];
    store.extend(SIGNAL[..X_LEN].iter().map(half));
    store.extend(SIGNAL[Y_START..Y_START + Y_LEN].iter().map(half));
    store.extend([0; OUT_WORDS]);
    let an = call.run(store, "on the Baseline A signal and template")?;
    let mut emitted = Vec::new();
    xcorr(&mut |word| emitted.push(word));
    if emitted.len() != 1 + OUT_WORDS {
        return Err("Baseline A must emit peak lag plus 47 i64 xcorr values".into());
    }
    let expected = &emitted[1..];
    let start = w.module.vars.len() + out.base as usize;
    for (name, level) in [("R-MIR", &an.profile.rmir), ("PISA-T", &an.profile.pisa)] {
        let words = outcome_words(&level.outcome).ok_or("whole xcorr entry stopped")?;
        if words.get(start..start + OUT_WORDS) != Some(expected) {
            return Err(format!("{name} xcorr output differs from Baseline A"));
        }
    }
    let mut totals = Totals::new(
        EntryShape::Slice {
            capacity: OUT_LEN as u32,
        },
        vec![X_LEN, Y_LEN],
        None,
    );
    totals.add(an);
    Ok(totals)
}
