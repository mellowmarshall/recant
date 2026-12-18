//! `recant profile --core` (#1999) on the real binary: the ledger of a
//! program's PISA-T run against `recant_core_model` called here on the
//! image `recant build` prints; the R-MIR stop of the issue's command; the
//! erased words of real runs that burn against `profile --energy`'s R-MIR
//! burn count, and none for a burn of a 0 word; the `--params` pick, both
//! refusals of a set, and the usage errors; the SS 125 °C (#2061) and
//! FF −40 °C (#2063) sets on chacha20_block, priced from that corner's
//! runs, and a corner the measured tables do not hold refused.

use crate::support::{Temp, csv, recant};
use recant_ast::runs::runs;
use recant_backend::Compiled;
use recant_cli::exit::Exit;
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Trap};
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::Base;
use recant_energy::calibrate::TYPICAL;
use recant_syntax::render::string;

const STAGE2_10MHZ: &str = include_str!("../../../recant-energy/params/stage2_10mhz.params");
const STAGE2_10MHZ_SS125: &str =
    include_str!("../../../recant-energy/params/stage2_10mhz_ss125.params");
const STAGE2_10MHZ_FF_M40: &str =
    include_str!("../../../recant-energy/params/stage2_10mhz_ff_m40.params");

fn ledger_json(file: &str, extra: &[&str]) -> String {
    let mut args = vec!["profile", file, "--core", "--json"];
    args.extend(extra);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    assert!(
        r.out.starts_with("{\"schema\":\"recant-core-ledger/2\""),
        "{}",
        r.out
    );
    r.out
}

pub(crate) fn compiled(path: &str) -> Compiled {
    let src = std::fs::read_to_string(path).expect("the example");
    let p = recant_syntax::parse_checked(&src).expect("parses and checks");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    let c = recant_mir::wf::check(&m).expect("well formed");
    recant_backend::compile(&c).expect("compiles")
}

fn ten_mhz() -> Prices {
    let t = Tables::committed().expect("the committed tables");
    Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices")
}

fn pair(x: (f64, f64)) -> String {
    format!("[{:e},{:e}]", x.0, x.1)
}

pub(crate) fn path(rel: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    p.to_str().expect("a UTF-8 path").to_owned()
}

fn number_after(text: &str, key: &str) -> u64 {
    let at = text.find(key).unwrap_or_else(|| panic!("{key}: {text}")) + key.len();
    let digits: String = text[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or_else(|_| panic!("{key}: {text}"))
}

fn rmir_burns(file: &str, run: &[&str]) -> u64 {
    let mut args = vec!["profile", file, "--energy", "--cmos-ops", "1", "--json"];
    args.extend(run);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let rmir = r.out.find("\"rmir\":").expect("the R-MIR level");
    let counts = r.out[rmir..].find("\"counts\":{").expect("its counts") + rmir;
    number_after(&r.out[counts..], "\"burn\":")
}

#[test]
fn profile_core_chacha20_block_equals_the_core_model_on_the_built_image() {
    let path = path("spec/lang/examples/scoped/chacha20_block.rc");
    let path = path.as_str();
    let src = std::fs::read_to_string(path).expect("the example");
    let run = runs(&src).expect("run lines").swap_remove(0);
    let budget = run.budget.to_string();
    let out = ledger_json(path, &["--store", &csv(&run.start), "--budget", &budget]);

    let built = recant(&["build", path]);
    assert_eq!(built.code, Exit::Ok, "{}", built.err);
    let image = recant_emu::asm::assemble(&built.out).expect("the built image assembles");
    let m = compiled(path).load(&run.start, Dir::Forward);
    assert_eq!(m.prog, image.machine.prog, "the built image is the run's");

    let p = ten_mhz();
    let t = Timing::at(p.hz).expect("the 10 MHz shape");
    let mut core = Core::new(t, UnFetch::Carried, vec![m.clone()]);
    core.run(DEFAULT_STEPS, |_, _| {}).expect("the core runs");
    assert_eq!(core.outcome(0).trap(), Some(Trap::THalt));
    let e = &core.events;
    let bits = Bits::of(&t, m.regs.len(), &[core.threads[0].touched], m.prog.len());
    assert!(e.cycles > e.retired && e.retired > 1000, "{e:?}");
    let counts = format!("\"cycles\":{},\"retired\":{},", e.cycles, e.retired);
    assert!(out.contains(&counts), "{counts}\n{out}");
    for (name, hold) in [("all", Hold::All), ("stopped", Hold::Stopped)] {
        for &eta in p.etas() {
            let l = Ledger::of(e, &bits, &p, eta, Gating::Clocked, hold);
            let row = format!(
                "{{\"hold\":\"{name}\",\"eta\":{eta},\"core\":{},\"restated\":{},",
                pair(l.core()),
                pair(l.core_restated())
            );
            assert!(out.contains(&row), "{row}\n{out}");
        }
    }
    assert!(out.contains("\"rmir\":{\"outcome\":\"["), "{out}");
    assert!(out.contains("\"stopped\":null},\"pisa\""), "{out}");
    assert!(
        out.contains("\"erased\":{\"words\":0,\"bits\":0,\"granularity\":\"word:"),
        "{out}"
    );
    assert!(out.contains("\"erased\":[0e0,0e0]"), "{out}");
}

#[test]
fn profile_core_issue_command_states_the_r_mir_stop() {
    let path = path("spec/lang/examples/scoped/chacha20_block.rc");
    let r = recant(&["profile", &path, "--core", "--json"]);
    assert_eq!(r.code, Exit::Stop, "{}", r.err);
    assert!(
        r.out.contains(
            "\"rmir\":{\"outcome\":\"stop SFuel\",\"stopped\":\"fuel\"},\"pisa\":{\"outcome\":\"["
        ),
        "{}",
        r.out
    );
    assert!(r.out.contains("\"ledgers\":["), "{}", r.out);
    assert_eq!(r.err.lines().count(), 1, "{}", r.err);
    assert!(
        r.err
            .contains("the R-MIR run stopped (fuel: stop SFuel), so the exit is 3; the core ledger is of the PISA-T run, which finished"),
        "{}",
        r.err
    );
    let text = recant(&["profile", &path, "--core"]);
    assert_eq!(text.code, Exit::Stop, "{}", text.err);
    assert!(
        text.out
            .contains("R-MIR outcome: stop SFuel (stopped: fuel)\nPISA-T outcome: ["),
        "{}",
        text.out
    );
}

#[test]
fn profile_core_erased_words_are_profile_energy_burns_on_real_runs() {
    let p = ten_mhz();
    let burn = p
        .params
        .costs
        .iter()
        .find(|c| c.class == "burn")
        .expect("the burn class");
    assert_eq!(burn.base, Base::Cmos);
    let each = (burn.k.lo * p.cmos.0, burn.k.hi * p.cmos.1);
    assert!(each.0 > 0.0 && each.1 >= each.0, "{each:?}");
    let rows = 2 * p.etas().len();
    let bench = "--fuel 12 --budget 12";
    let cases = [
        ("spec/lang/examples/memory/burn.rc", "--store 3,0", 1),
        ("spec/lang/examples/memory/burn.rc", "--store 0,0", 0),
        ("spec/bench/chacha20_burn.rc", "--input 1", 16),
        ("spec/bench/chacha20_burn.rc", "--input 3", 48),
    ];
    for (file, run, words) in cases {
        let file = path(file);
        let mut run: Vec<&str> = run.split(' ').collect();
        if file.ends_with("chacha20_burn.rc") {
            run.extend(bench.split(' '));
        }
        assert_eq!(rmir_burns(&file, &run), words, "{file} {run:?}");
        let out = ledger_json(&file, &run);
        if file.ends_with("chacha20_burn.rc") {
            let outputs = out.matches(" out [").count();
            assert_eq!(outputs, 2, "both outcomes show the output stream: {out}");
        }
        let erased = format!("\"erased\":{{\"words\":{words},\"bits\":{},", 32 * words);
        assert!(out.contains(&erased), "{erased}\n{out}");
        let burns = number_after(&out, "\"burns\":");
        assert_eq!(burns, 2 * words, "every burn is two BURNs: {out}");
        let n = words as f64;
        let priced = format!("\"erased\":{}", pair((n * each.0, n * each.1)));
        assert_eq!(out.matches(&priced).count(), rows, "{priced}\n{out}");
    }

    let zero = Temp::with(
        "zero_burn.rc",
        "x y\n\nprocedure main\n  y += 1;\n  burn x\n",
    );
    let zero = zero.path().to_str().expect("a UTF-8 path");
    assert_eq!(rmir_burns(zero, &["--store", "0,0"]), 1);
    let out = ledger_json(zero, &["--store", "0,0"]);
    assert!(
        out.contains("\"erased\":{\"words\":0,\"bits\":0,"),
        "a burn of a 0 word erases nothing: {out}"
    );
    assert_eq!(number_after(&out, "\"burns\":"), 2, "{out}");

    let file = path("spec/lang/examples/memory/burn.rc");
    let text = recant(&["profile", &file, "--core", "--store", "3,0"]);
    assert_eq!(text.code, Exit::Ok, "{}", text.err);
    let line = "erased words: 1, 32 bits (word: 32 bits a word erased, an upper bound when a word holds fewer live bits); 2 BURN retired, 1 of a 0 word;";
    assert!(text.out.contains(line), "{line}\n{}", text.out);
    assert!(
        text.out.contains("idle contexts stopped (#301)"),
        "{}",
        text.out
    );
}

#[test]
fn profile_core_prices_at_the_params_pick_and_refuses_other_sets_and_reports() {
    let file = path("spec/lang/examples/memory/burn.rc");
    let file = file.as_str();
    let params = path("crates/recant-energy/params/stage2_1mhz.params");
    let out = ledger_json(file, &["--params", &params]);
    assert!(
        out.contains("\"set\":\"stage2-1MHz\",\"label\":\"UNCALIBRATED"),
        "{out}"
    );
    assert!(out.contains("\"hz\":1000000,"), "{out}");

    let refused = |params: &str, why: &str| {
        let r = recant(&["profile", file, "--core", "--params", params]);
        assert_eq!(r.code, Exit::Usage, "{}", r.err);
        assert!(r.err.contains(why), "{why}: {}", r.err);
        assert!(r.out.is_empty(), "{}", r.out);
    };
    refused(
        &path("crates/recant-energy/params/assumed.params"),
        "no `calibration` line",
    );
    let renamed = Temp::with(
        "renamed.params",
        &STAGE2_10MHZ.replacen("stage2-10MHz", "stage2-20MHz", 1),
    );
    refused(
        renamed.path().to_str().expect("a UTF-8 path"),
        "`stage2-20MHz` is not a stage-2 set of a clock pick (stage2-10MHz, stage2-1MHz)",
    );
    let burn = "class burn  data cmos 1  [I]";
    assert_eq!(STAGE2_10MHZ.matches(burn).count(), 1);
    let edited = Temp::with(
        "edited.params",
        &STAGE2_10MHZ.replace(burn, "class burn  data cmos 2  [I]"),
    );
    refused(
        edited.path().to_str().expect("a UTF-8 path"),
        "not the stage2-10MHz set the measured tables compose",
    );

    let both = recant(&["profile", file, "--core", "--energy"]);
    assert_eq!(both.code, Exit::Usage, "{}", both.err);
    assert!(
        both.err.contains("`--energy` and `--core` together"),
        "{}",
        both.err
    );
    let alone = recant(&["profile", file, "--params", &params]);
    assert_eq!(alone.code, Exit::Usage, "{}", alone.err);
    assert!(
        alone.err.contains("`--params` is for --energy or --core"),
        "{}",
        alone.err
    );
}

/// The example of the corner tests.
const CHACHA20: &str = "spec/lang/examples/scoped/chacha20_block.rc";

/// The core's own energy (the ledger at η = 1, no clock loss) at a corner
/// set over the TT set's, and that corner's held-bit and datapath pass
/// ratios.
struct Own {
    ratio: (f64, f64),
    held: f64,
    pass: (f64, f64),
}

/// The corner set `params` (its text `set`, `name` at 10 MHz and `corner`)
/// on chacha20_block on the real binary: every ledger row is the core
/// model's at that corner's prices, with the TT r, memory and η; the label
/// is UNCALIBRATED with the gate open, and both forms state the set's
/// omitted line and its TT values [I], which the TT set's output does not.
fn corner_set_core(params: &str, set: &str, name: &str, corner: (&str, &str)) -> Own {
    let path = path(CHACHA20);
    let path = path.as_str();
    let src = std::fs::read_to_string(path).expect("the example");
    let run = runs(&src).expect("run lines").swap_remove(0);
    let (store, budget) = (csv(&run.start), run.budget.to_string());
    let params = self::path(params);
    let out = ledger_json(
        path,
        &["--store", &store, "--budget", &budget, "--params", &params],
    );
    let label = format!(
        "\"set\":\"{name}\",\"label\":\"UNCALIBRATED ({name}, assumed inputs; gate open)\""
    );
    assert!(out.contains(&label), "{out}");
    let text = recant(&[
        "profile", path, "--core", "--store", &store, "--budget", &budget, "--params", &params,
    ]);
    assert_eq!(text.code, Exit::Ok, "{}", text.err);
    let set = recant_energy::parse(set).expect("the corner set");
    let notes = recant_energy::set_assumed(&set);
    let tt_value = "TT value, no run at this corner";
    for name in [
        "eta",
        "class memory",
        "assume corner-r-tt",
        "assume corner-cmos-tt",
    ] {
        let source = notes
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name}"))
            .1;
        assert!(source.contains(tt_value), "{name}: {source}");
        let note = format!(
            "{{\"name\":{},\"source\":{}}}",
            string(name),
            string(source)
        );
        assert!(out.contains(&note), "{note}\n{out}");
        let line = format!("  {name:<22} [I]  {source}\n");
        assert!(text.out.contains(&line), "{line}\n{}", text.out);
    }
    let vt = "assume corner-sram-vt-tt";
    let sram_tt = recant_energy::calibrate::sram_vt_from_tt(corner);
    let found_vt = notes.iter().find(|(n, _)| n == vt);
    let omitted = set.omitted.as_deref().expect("omitted");
    assert!(omitted.contains("standing hold (TT value, no run at this corner: "));
    if sram_tt {
        let (_, source) = found_vt.unwrap_or_else(|| panic!("{vt}"));
        assert!(
            source.contains("SRAM Vt shift fitted at TT 25 °C"),
            "{source}"
        );
        let note = format!("{{\"name\":{},\"source\":{}}}", string(vt), string(source));
        assert!(out.contains(&note), "{note}\n{out}");
        let line = format!("  {vt:<22} [I]  {source}\n");
        assert!(text.out.contains(&line), "{line}\n{}", text.out);
        assert!(
            omitted
                .contains("the TT 25 °C fit in this corner's runs, [I], assume corner-sram-vt-tt")
        );
    } else {
        assert!(found_vt.is_none(), "unexpected {vt}: {found_vt:?}");
        assert!(!out.contains(vt), "{out}");
        assert!(!text.out.contains(vt), "{}", text.out);
        assert!(!omitted.contains("corner-sram-vt-tt"), "{omitted}");
    }
    assert!(
        out.contains(&format!("\"omitted\":{},\"assumed\":[", string(omitted))),
        "{out}"
    );
    assert!(text.out.contains(&format!(
        "omitted from every figure: {omitted}\n[I] inputs of the set:\n"
    )));
    let tt = ledger_json(path, &["--store", &store, "--budget", &budget]);
    assert!(
        tt.contains(",\"assumed\":[{\"name\":\"class forward\","),
        "{tt}"
    );
    assert!(!tt.contains(tt_value) && !tt.contains("corner-"), "{tt}");

    let t = Tables::committed().expect("the committed tables");
    let c = Prices::at(&t, 10e6, corner, name).expect("the corner prices");
    let tt = ten_mhz();
    assert_eq!(c.r, tt.r);
    assert_eq!(c.memory, tt.memory);
    assert_eq!(c.etas(), tt.etas());
    let m = compiled(path).load(&run.start, Dir::Forward);
    let timing = Timing::at(c.hz).expect("the 10 MHz shape");
    let mut core = Core::new(timing, UnFetch::Carried, vec![m.clone()]);
    core.run(DEFAULT_STEPS, |_, _| {}).expect("the core runs");
    let e = &core.events;
    let bits = Bits::of(
        &timing,
        m.regs.len(),
        &[core.threads[0].touched],
        m.prog.len(),
    );
    for (name, hold) in [("all", Hold::All), ("stopped", Hold::Stopped)] {
        for &eta in c.etas() {
            let l = Ledger::of(e, &bits, &c, eta, Gating::Clocked, hold);
            let row = format!(
                "{{\"hold\":\"{name}\",\"eta\":{eta},\"core\":{},\"restated\":{},",
                pair(l.core()),
                pair(l.core_restated())
            );
            assert!(out.contains(&row), "{row}\n{out}");
        }
    }
    let own = |p: &Prices| Ledger::of(e, &bits, p, 1.0, Gating::Clocked, Hold::All).core();
    let (o_c, o_tt) = (own(&c), own(&tt));
    Own {
        ratio: (o_c.0 / o_tt.0, o_c.1 / o_tt.1),
        held: c.hold / tt.hold,
        pass: (c.pass.0 / tt.pass.0, c.pass.1 / tt.pass.1),
    }
}

/// `x` lies between `a` and `b`.
fn within(x: f64, a: f64, b: f64) -> bool {
    x >= a.min(b) && x <= a.max(b)
}

/// The FF −40 °C set (#2063, [`corner_set_core`]): the core's own energy
/// over the TT set's lies between the corner's held-bit ratio (1.081) and
/// its datapath pass ratios (1.077 at the median end, 0.984 at the p90 end).
#[test]
fn profile_core_prices_chacha20_block_at_ff_m40_from_the_corner_runs() {
    let o = corner_set_core(
        "crates/recant-energy/params/stage2_10mhz_ff_m40.params",
        STAGE2_10MHZ_FF_M40,
        "stage2-10MHz-FFm40",
        ("FF", "-40"),
    );
    assert!(
        within(o.ratio.0, o.held, o.pass.0) && within(o.ratio.1, o.held, o.pass.1),
        "own {:?} against held {} and pass {:?}",
        o.ratio,
        o.held,
        o.pass
    );
    assert!((1.080..1.082).contains(&o.held), "{}", o.held);
    assert!(
        (1.076..1.078).contains(&o.pass.0) && (0.983..0.985).contains(&o.pass.1),
        "{:?}",
        o.pass
    );
}

/// The SS 125 °C set (#2061, [`corner_set_core`]): the core's own energy
/// rises over the TT set's by the corner's datapath pass and held-bit
/// ratios; a corner with no datapath run (FF 125 °C) is refused, and a set
/// renamed to another corner, or with the TT E_cell low end or the TT D in
/// its place, is not the one the tables compose there.
#[test]
fn profile_core_prices_chacha20_block_at_ss125_from_the_corner_runs() {
    let o = corner_set_core(
        "crates/recant-energy/params/stage2_10mhz_ss125.params",
        STAGE2_10MHZ_SS125,
        "stage2-10MHz-SS125",
        ("SS", "125"),
    );
    assert!(
        within(o.ratio.0, o.held, o.pass.0) && within(o.ratio.1, o.held, o.pass.1),
        "own {:?} against held {} and pass {:?}",
        o.ratio,
        o.held,
        o.pass
    );
    assert!((5.89..5.90).contains(&o.held), "{}", o.held);

    let path = path(CHACHA20);
    let path = path.as_str();
    let refused = |text: &str, why: &str| {
        let f = Temp::with("corner.params", text);
        let r = recant(&[
            "profile",
            path,
            "--core",
            "--params",
            f.path().to_str().expect("a UTF-8 path"),
        ]);
        assert_eq!(r.code, Exit::Usage, "{}", r.err);
        assert!(r.err.contains(why), "{why}: {}", r.err);
        assert!(r.out.is_empty(), "{}", r.out);
    };
    refused(
        &STAGE2_10MHZ_SS125.replacen("stage2-10MHz-SS125", "stage2-10MHz-FF125", 1),
        "`stage2-10MHz-FF125`: the measured tables hold no FF 125 °C run at the stage2-10MHz pick (TT 25 °C, SS -40 °C, SS 125 °C, FF -40 °C)",
    );
    refused(
        &STAGE2_10MHZ_SS125.replacen("stage2-10MHz-SS125", "stage2-10MHz-SSm40", 1),
        "not the stage2-10MHz-SSm40 set the measured tables compose",
    );
    let value = |text: &'static str, name: &str| {
        let line = text.lines().find(|l| l.starts_with(&format!("{name}  ")));
        line.and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or_else(|| panic!("{name}"))
    };
    let composed = "not the stage2-10MHz-SS125 set the measured tables compose (crates/recant-energy/src/calibrate.rs)";
    let (e_ss, e_tt) = (
        value(STAGE2_10MHZ_SS125, "E_cell/E_CMOS"),
        value(STAGE2_10MHZ, "E_cell/E_CMOS"),
    );
    let tt_low = format!(
        "{}..{}",
        e_tt.split("..").next().expect("low"),
        e_ss.split("..").nth(1).expect("high")
    );
    let (d_ss, d_tt) = (
        value(STAGE2_10MHZ_SS125, "D/E_CMOS"),
        value(STAGE2_10MHZ, "D/E_CMOS"),
    );
    for (from, to) in [(e_ss, tt_low.as_str()), (d_ss, d_tt)] {
        assert_ne!(from, to);
        assert_eq!(STAGE2_10MHZ_SS125.matches(from).count(), 1, "{from}");
        refused(&STAGE2_10MHZ_SS125.replacen(from, to, 1), composed);
    }
}
