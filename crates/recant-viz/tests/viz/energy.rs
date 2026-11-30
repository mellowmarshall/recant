//! View 3 against the engine's ledger and Baseline A, and against the
//! committed MODEL.md tables that `recant-engine-report` generates.

use recant_engine::cases;
use recant_engine::prices::{Prices, Tables};
use recant_viz::energy_view::{comparison, svg};

use crate::expect::{self, check, data};
use crate::xml::parse;

const MODEL_MD: &str = include_str!("../../../../spec/engine/MODEL.md");

#[test]
fn every_energy_datum_is_the_ledger_or_baseline_a() {
    let cs = cases::all().unwrap();
    let prices = Prices::all(&Tables::committed().unwrap()).unwrap();
    assert!(prices.len() >= 2);
    for p in &prices {
        let c = comparison(&cs, p).unwrap();
        let root = parse(&svg(&c).unwrap()).unwrap();
        assert_eq!(root.attr("data-view"), Some("energy"));
        assert_eq!(root.attr("data-set"), Some(p.name.as_str()));
        let want = expect::energy(&cs, p);
        // CRC-32 twice (crc32, crc32_table), ChaCha20, the FIR, the FFT.
        assert_eq!(want.len(), 5 * 5);
        check(&root, &want);
    }
}

#[test]
fn the_energy_view_is_labelled_with_its_set_word() {
    let cs = cases::all().unwrap();
    for p in Prices::all(&Tables::committed().unwrap()).unwrap() {
        // #23's gate is closed at 10 MHz and open at 1 MHz.
        let closed = p.name == "stage2-10MHz";
        let word = if closed { "CALIBRATED" } else { "UNCALIBRATED" };
        assert_eq!(p.params.calibration.calibrated, closed);
        assert!(p.label().starts_with(&format!("{word} (")));
        let c = comparison(&cs, &p).unwrap();
        assert_eq!(c.word(), word);
        let text = svg(&c).unwrap();
        let root = parse(&text).unwrap();
        assert_eq!(root.attr("data-calibration"), Some(word));
        assert!(root.find("title")[0].text.ends_with(&format!("— {word}")));
        let desc = &root.find("desc")[0].text;
        assert!(!c.assumed.is_empty() && c.assumed == p.assumed());
        for a in ["class forward", "class control", "assume levels-7/4"] {
            assert!(c.assumed.iter().any(|x| x == a), "{a}");
        }
        // the 10 MHz memory class is measured (#996), with its own [I] lines
        let has = |a: &str| c.assumed.iter().any(|x| x == a);
        assert_eq!(has("class memory"), !closed, "{}", p.name);
        assert_eq!(has("assume exch-bank-slice"), closed, "{}", p.name);
        assert!(
            desc.contains(&format!("[I]: {}", c.assumed.join(", "))),
            "{desc}"
        );
        let banner = root
            .find("g")
            .into_iter()
            .find(|g| g.attr("class") == Some("banner"))
            .expect("no banner");
        assert_eq!(banner.attr("data-calibration"), Some(word));
        let words = banner.all_text();
        assert_eq!(words.contains("⚠ UNCALIBRATED"), !closed, "{words}");
        assert!(words.contains(&p.label()), "{words}");
        let all = root.all_text();
        assert!(
            all.contains("No Baseline A row, not compared: ChaCha20 quarter round, INT8 GEMM tile")
        );
        assert_eq!(text, svg(&comparison(&cs, &p).unwrap()).unwrap());
    }
}

#[test]
fn the_energy_data_print_as_model_md_rows() {
    // Each compared row, printed as MODEL.md prints it (nJ, 3 decimals),
    // is a row of the committed report at the same pick and η.
    let cs = cases::all().unwrap();
    for p in Prices::all(&Tables::committed().unwrap()).unwrap() {
        let c = comparison(&cs, &p).unwrap();
        let got = data(&parse(&svg(&c).unwrap()).unwrap());
        let section = MODEL_MD
            .split("\n### ")
            .find(|s| s.starts_with(&format!("Against Baseline A at {} (", p.name)))
            .expect("no section");
        assert!(section.contains(&format!("({})", p.label())));
        for (i, r) in c.rows.iter().enumerate() {
            let v = |s: &str| got[&(s.to_string(), i)].parse::<f64>().unwrap() * 1e9;
            let row = format!(
                "| {} | `{}` {:.3} | {} | {:.3}..{:.3} | {:.3}..{:.3} |",
                r.kernel,
                r.workload,
                v("baseline_a"),
                expect::eta(&p),
                v("clocked_low"),
                v("clocked_high"),
                v("gated_low"),
                v("gated_high"),
            );
            assert!(section.contains(&row), "MODEL.md has no row {row}");
        }
    }
}
