//! The run store of the bank co-simulation ([`crate::bank_cosim_run`];
//! issue #295): per ngspice run, the chain checks' outcome and the waveform
//! columns the analysis reads, one file per run. The key carries the deck's
//! fingerprint and the chain checks' source fingerprint, so a changed deck
//! or check never reuses a run. The analysis ([`crate::bank_cosim`]) runs
//! on every read: no analysed number is stored.
//!
//! **Format.** A magic word, the outcome's numbers (f64), then each column:
//! its name, its width (time as f64, the node voltages and branch currents
//! as f32: 6e-8 relative, far below the energy balance's 1e-3 test), its
//! values. Little-endian.

use crate::energy::Table;
use crate::lal2_chain_jobs::{fingerprint, from_numbers, to_numbers};
use crate::lal2_chain_run::Outcome;
use std::path::Path;

/// The format's version (part of every key). 3: the runs keep only the
/// vectors they write and their steering reads (issue #330), so no run
/// made before is reused.
pub const VERSION: u32 = 3;

const MAGIC: &[u8; 8] = b"rcbank02";

/// The store key of a run: `kind` (block or co-sim), its label, the deck
/// `deck`.
pub fn key(kind: &str, label: &str, deck: &str) -> String {
    let checks = fingerprint(include_str!("lal2_chain_run.rs"));
    format!(
        "{VERSION}-{kind}-{}-{:016x}-{checks:016x}",
        label.replace(' ', "_"),
        fingerprint(deck)
    )
}

fn put(b: &mut Vec<u8>, x: u64) {
    b.extend(x.to_le_bytes());
}

/// The bytes of the outcome `o` and the columns `cols` of `tab`.
pub fn encode(o: &Outcome, tab: &Table, cols: &[String]) -> Result<Vec<u8>, String> {
    let mut b = MAGIC.to_vec();
    let n = to_numbers(o);
    put(&mut b, n.len() as u64);
    n.iter().for_each(|x| b.extend(x.to_le_bytes()));
    put(&mut b, cols.len() as u64);
    for c in cols {
        let v = tab.get(c).ok_or(format!("no {c} in the waveform"))?;
        put(&mut b, c.len() as u64);
        b.extend(c.as_bytes());
        let wide = c == "time";
        put(&mut b, v.len() as u64);
        b.push(if wide { 8 } else { 4 });
        for x in v {
            if wide {
                b.extend(x.to_le_bytes());
            } else {
                b.extend((*x as f32).to_le_bytes());
            }
        }
    }
    Ok(b)
}

/// A reader over bytes.
struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, b) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = b;
        Some(a)
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn f32(&mut self) -> Option<f64> {
        Some(f64::from(f32::from_le_bytes(
            self.take(4)?.try_into().ok()?,
        )))
    }
}

/// The outcome (units `names`) and the columns from bytes (`None`: not a
/// whole run).
pub fn decode(b: &[u8], names: &[String]) -> Option<(Outcome, Table)> {
    let mut r = Rd(b);
    (r.take(8)? == MAGIC).then_some(())?;
    let n = r.u64()? as usize;
    let nums = (0..n).map(|_| r.f64()).collect::<Option<Vec<_>>>()?;
    let o = from_numbers(&nums, names)?;
    let mut tab = Table::new();
    for _ in 0..r.u64()? {
        let len = r.u64()? as usize;
        let name = String::from_utf8(r.take(len)?.to_vec()).ok()?;
        let rows = r.u64()? as usize;
        let wide = r.take(1)?[0] == 8;
        let v = (0..rows)
            .map(|_| if wide { r.f64() } else { r.f32() })
            .collect::<Option<Vec<_>>>()?;
        tab.insert(name, v);
    }
    r.0.is_empty().then_some((o, tab))
}

/// The run stored at `path`, if whole.
pub fn load(path: &Path, names: &[String]) -> Option<(Outcome, Table)> {
    decode(&std::fs::read(path).ok()?, names)
}

/// Store `bytes` at `path` (written beside it, then renamed: a stopped
/// run leaves no partial file). Each writer has its own temporary file
/// (process id and a per-process counter), so concurrent writers of one
/// run do not share a path (#307); the last complete write wins.
pub fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("part-{}-{n}", std::process::id()));
    let stored = std::fs::write(&tmp, bytes)
        .map_err(|e| format!("{}: {e}", tmp.display()))
        .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())));
    if stored.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    stored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;
    use crate::lal2_chain_run::{CycleEnergy, Unit};

    /// Many writers of one run key at once: every save succeeds and the
    /// stored file is one whole write (#307).
    #[test]
    fn concurrent_writers_of_one_key_all_succeed() {
        // removed on drop, so a failed run leaves nothing behind
        struct Dir(std::path::PathBuf);
        impl Drop for Dir {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.0).ok();
            }
        }
        let dir =
            Dir(std::env::temp_dir().join(format!("recant-store-race-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).expect("dir");
        let path = dir.0.join("run.bin");
        let writers: Vec<_> = (0..16u8)
            .map(|w| {
                let path = path.clone();
                std::thread::spawn(recant_meter::carry(move || {
                    let bytes = vec![w; 1 << 16];
                    (0..8)
                        .map(|_| save(&path, &bytes))
                        .collect::<Result<Vec<_>, _>>()
                }))
            })
            .collect();
        for w in writers {
            w.join().expect("writer").expect("every save succeeds");
        }
        let got = std::fs::read(&path).expect("stored");
        assert_eq!(got.len(), 1 << 16);
        assert!(got.iter().all(|b| *b == got[0]), "one whole write");
    }

    fn outcome() -> Outcome {
        Outcome {
            cycles: 2,
            clocks: Flow {
                delivered: 1.0,
                returned: 0.5,
            },
            clamps: Flow::default(),
            gated: Flow::default(),
            supply: Flow::default(),
            extra: Flow::default(),
            loads: 0.25,
            start: 0.01,
            points: 3,
            units: vec![(
                "g_".into(),
                Unit {
                    track: 0.02,
                    swing: 0.01,
                    rule: 0.003,
                    energy: 1e-15,
                    by_cycle: vec![[0.01, 5e-16], [0.02, 5e-16]],
                },
            )],
            by_cycle: vec![CycleEnergy::default(); 2],
        }
    }

    #[test]
    fn runs_round_trip() {
        let names = vec!["g_".to_string()];
        let mut tab = Table::new();
        tab.insert("time".into(), vec![0.0, 1.234_567_890_123e-9, 7e-6]);
        tab.insert("v(bk)".into(), vec![0.35, 0.312_5, 0.7]);
        tab.insert("i(vph3)".into(), vec![1e-6, -2e-7, 0.0]);
        let cols: Vec<String> = ["time", "v(bk)", "i(vph3)"].map(String::from).to_vec();
        let b = encode(&outcome(), &tab, &cols).unwrap();
        let (o, back) = decode(&b, &names).unwrap();
        assert_eq!(o, outcome());
        // time exact, the rest to f32
        assert_eq!(back["time"], tab["time"]);
        for c in ["v(bk)", "i(vph3)"] {
            for (a, x) in back[c].iter().zip(&tab[c]) {
                assert!((a - x).abs() <= 1e-7 * x.abs(), "{c}");
            }
        }
        // a truncated or foreign entry is a miss
        assert!(decode(&b[..b.len() - 1], &names).is_none());
        assert!(decode(&b, &["g_".to_string(), "p_".to_string()]).is_none());
        assert!(encode(&outcome(), &tab, &["v(l)".to_string()]).is_err());
        // the key follows the deck
        assert_ne!(key("cosim", "all-0", "a"), key("cosim", "all-0", "b"));
    }
}
