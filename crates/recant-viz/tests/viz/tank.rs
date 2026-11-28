//! View 2 against `recant_engine::tank_trace::rows` and the TSV that
//! `recant-engine-report --tank-trace` writes from it.

use recant_engine::cases;
use recant_engine::ledger::Mode;
use recant_engine::tank_trace::{self, Trace};
use recant_viz::tank_view::{TankPanel, svg};

use crate::expect::{self, check, data};
use crate::xml::parse;

fn traces() -> Vec<(cases::Case, Trace)> {
    cases::all()
        .unwrap()
        .into_iter()
        .map(|c| {
            assert!(c.matches_golden, "{} is not its golden function", c.name);
            let t = tank_trace::rows(c.run.engine.array().config(), Mode::Gated).unwrap();
            (c, t)
        })
        .collect()
}

#[test]
fn every_kernel_trace_datum_is_the_engine_trace() {
    let all = traces();
    assert_eq!(all.len(), 6);
    for window in [64, 16] {
        for (c, t) in &all {
            let p = TankPanel {
                kernel: c.name,
                key: c.key,
                trace: t,
                window,
            };
            let root = parse(&svg(&p).unwrap()).unwrap();
            assert_eq!(root.attr("data-view"), Some("tank"));
            assert_eq!(root.attr("data-kernel"), Some(c.key));
            assert_eq!(root.attr("data-mode"), Some("Gated"));
            let shown = t.rows.len().min(window);
            assert_eq!(root.attr("data-cycles"), Some(shown.to_string().as_str()));
            let want = expect::tank(t, window);
            assert_eq!(want.len(), shown * (8 + 2) + 3);
            check(&root, &want);
        }
    }
}

#[test]
fn the_trace_data_match_the_engine_report_tsv() {
    // The per-cycle TSV of `recant-engine-report --tank-trace KERNEL`,
    // parsed column by column, carries the same bits as the view.
    for (c, t) in traces() {
        let p = TankPanel {
            kernel: c.name,
            key: c.key,
            trace: &t,
            window: 64,
        };
        let got = data(&parse(&svg(&p).unwrap()).unwrap());
        let tsv = t.tsv();
        let mut lines = tsv.lines();
        let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
        for line in lines.take(p.shown()) {
            let cells: Vec<&str> = line.split('\t').collect();
            let cycle: usize = cells[0].parse().unwrap();
            for (h, cell) in head.iter().zip(&cells).skip(1) {
                let key = match *h {
                    "hold_stages" => ("hold_stages".to_string(), 0),
                    "enable_j" => continue,
                    h => match h.strip_prefix("op_stages_p") {
                        Some(i) => (format!("phase {i}"), cycle),
                        None => (h.to_string(), cycle),
                    },
                };
                let v: f64 = cell.parse().unwrap();
                let src: f64 = got[&key].parse().unwrap();
                assert_eq!(v.to_bits(), src.to_bits(), "{} {key:?}", c.key);
            }
        }
    }
}

#[test]
fn a_short_run_is_drawn_whole_and_a_long_one_windowed() {
    let all = traces();
    let (qr, t) = all.iter().find(|(c, _)| c.key == "chacha20-qr").unwrap();
    assert_eq!(t.rows.len(), 20);
    let p = TankPanel {
        kernel: qr.name,
        key: qr.key,
        trace: t,
        window: 64,
    };
    assert_eq!(p.shown(), 20);
    let text = parse(&svg(&p).unwrap()).unwrap().all_text();
    assert!(text.contains("first 20 of 20 cycles"), "{text}");
    let (crc, t) = all.iter().find(|(c, _)| c.key == "crc32").unwrap();
    let p = TankPanel {
        kernel: crc.name,
        key: crc.key,
        trace: t,
        window: 64,
    };
    assert_eq!(p.shown(), 64);
    let root = parse(&svg(&p).unwrap()).unwrap();
    let text = root.all_text();
    assert!(
        text.contains(&format!("first 64 of {} cycles", t.rows.len())),
        "{text}"
    );
    for s in [
        "phase",
        "load (pF)",
        "cycle",
        "data load (data_f)",
        "ballast (ballast_f)",
    ] {
        assert!(text.contains(s), "no {s}");
    }
    assert_eq!(svg(&p).unwrap(), svg(&p).unwrap());
}
