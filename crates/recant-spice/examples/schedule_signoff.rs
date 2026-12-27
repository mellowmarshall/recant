//! Post-layout `ngspice 45.2` schedule-comparison signoff example (#2506).
//!
//! Runs all four canonical resonant clock benchmarks (`ripple_carry_adder` 2LAL,
//! `fft8_q15_butterfly` 2LAL, `fft8_q15_butterfly` S2LAL, and Edition `"2028"`
//! `multi_island_hybrid_bond`) through live `ngspice 45.2`, writing
//! `schedule_signoff.json`, `schedule_signoff.md`, and every emitted `.sp` deck
//! to the output directory passed as the first argument (default: `.`).

use std::fs;
use std::path::PathBuf;

use recant_spice::schedule_signoff::{
    ScheduleKind, canonical_benchmarks, emit_deck, locate_ngspice, run_suite_spice, suite_to_json,
    suite_to_markdown,
};

fn main() -> Result<(), String> {
    let out_dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let decks_dir = out_dir.join("decks");
    fs::create_dir_all(&decks_dir).map_err(|e| format!("create decks dir: {e}"))?;

    let tools = locate_ngspice().map_err(|e| e.to_string())?;
    let benchmarks = canonical_benchmarks();

    for bench in &benchmarks {
        for cand in &bench.candidates {
            let emitted = emit_deck(bench, cand).map_err(|e| e.to_string())?;
            let deck_path = decks_dir.join(format!("{}__{}.sp", bench.id, cand.name));
            fs::write(&deck_path, &emitted.deck)
                .map_err(|e| format!("write {}: {e}", deck_path.display()))?;
        }
    }

    let report = run_suite_spice(&benchmarks, &tools).map_err(|e| e.to_string())?;
    let json = suite_to_json(&report);
    let md = suite_to_markdown(&report);

    let json_path = out_dir.join("schedule_signoff.json");
    let md_path = out_dir.join("schedule_signoff.md");
    fs::write(&json_path, &json).map_err(|e| format!("write {}: {e}", json_path.display()))?;
    fs::write(&md_path, &md).map_err(|e| format!("write {}: {e}", md_path.display()))?;

    println!(
        "| Benchmark | Edition | Family | Unb eta | Bal eta | Unb PAPR | Bal PAPR | Unb Skew (ps) | Bal Skew (ps) | Unb E_diss (fJ) | Bal E_diss (fJ) | Agree |"
    );
    println!("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |");
    for b in &report.benchmarks {
        let unb = b
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::Unbalanced)
            .and_then(|c| c.spice.as_ref())
            .ok_or_else(|| format!("missing unbalanced SPICE result in {}", b.benchmark_id))?;
        let bal = b
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::PhaseBalanced)
            .and_then(|c| c.spice.as_ref())
            .ok_or_else(|| format!("missing balanced SPICE result in {}", b.benchmark_id))?;
        let agree = b.ranking.ranking_agrees.unwrap_or(false);
        println!(
            "| {} | {} | {} | {:.4} | {:.4} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} |",
            b.benchmark_id,
            b.edition,
            b.family.as_str(),
            unb.eta_recovery,
            bal.eta_recovery,
            unb.i_ripple_papr,
            bal.i_ripple_papr,
            unb.skew_ps,
            bal.skew_ps,
            unb.e_diss_fj,
            bal.e_diss_fj,
            if agree { "PASS" } else { "FAIL" }
        );
        if !agree || !b.ranking.analytical_beats_unbalanced {
            return Err(format!("ranking disagreement on {}", b.benchmark_id));
        }
    }
    Ok(())
}
