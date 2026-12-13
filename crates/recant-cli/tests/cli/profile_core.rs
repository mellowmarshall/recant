//! `recant profile --core` (#1999) on the real binary: the ledger of a
//! program's PISA-T run against `recant_core_model` called here on the
//! image `recant build` prints, the erased bits of a run that burns and of
//! one that does not, the `--params` pick, and the usage errors.

use crate::support::{csv, examples_dir, recant};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, runs};
use recant_backend::Compiled;
use recant_cli::args::{Engine, RunOpts};
use recant_cli::exit::Exit;
use recant_cli::profile::{Class, profile};
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Trap};
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::Base;

fn ledger_json(file: &str, extra: &[&str]) -> String {
    let mut args = vec!["profile", file, "--core", "--json"];
    args.extend(extra);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    assert!(
        r.out.starts_with("{\"schema\":\"recant-core-ledger/1\""),
        "{}",
        r.out
    );
    r.out
}

fn compiled(path: &str) -> Compiled {
    let src = std::fs::read_to_string(path).expect("the example");
    let p = recant_syntax::parse_checked(&src).expect("parses and checks");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    let c = recant_mir::wf::check(&m).expect("well formed");
    recant_backend::compile(&c).expect("compiles")
}

fn ten_mhz() -> Prices {
    let t = Tables::committed().expect("the committed tables");
    Prices::at(&t, 10e6, "stage2-10MHz").expect("the 10 MHz prices")
}

fn pair(x: (f64, f64)) -> String {
    format!("[{:e},{:e}]", x.0, x.1)
}

#[test]
fn profile_core_chacha20_block_equals_the_core_model_on_the_built_image() {
    let path = examples_dir().join("scoped/chacha20_block.rc");
    let path = path.to_str().expect("a UTF-8 path");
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
    assert!(out.contains("\"erased\":{\"burns\":0,\"bits\":0,"), "{out}");
    assert!(out.contains("\"erased\":[0e0,0e0]"), "{out}");
}

#[test]
fn profile_core_prices_the_erased_bits_of_a_burn_and_none_without_one() {
    let path = examples_dir().join("memory/burn.rc");
    let path = path.to_str().expect("a UTF-8 path");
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

    let o = RunOpts {
        store: Some(vec![3, 0]),
        backward: false,
        engine: Engine::Mir,
        fuel: DEFAULT_FUEL,
        budget: DEFAULT_BUDGET,
        steps: DEFAULT_STEPS,
    };
    let (prof, _) = profile(path, None, &o, false).expect("profiles");
    assert_eq!(prof.rmir.get(Class::Burn), 1);
    let burns = prof.pisa.get(Class::Burn);
    assert!(burns >= 1, "{burns}");

    let burned = ledger_json(path, &["--store", "3,0"]);
    let erased = format!(
        "\"erased\":{{\"burns\":{burns},\"bits\":{},\"class\":{{\"base\":\"cmos\"",
        32 * burns
    );
    assert!(burned.contains(&erased), "{erased}\n{burned}");
    let rows = 2 * p.etas().len();
    let n = burns as f64;
    let priced = format!("\"erased\":{}", pair((n * each.0, n * each.1)));
    assert_eq!(burned.matches(&priced).count(), rows, "{priced}\n{burned}");

    let clean = ledger_json(path, &["--store", "0,0"]);
    assert!(
        clean.contains("\"erased\":{\"burns\":0,\"bits\":0,"),
        "{clean}"
    );
    assert_eq!(
        clean.matches("\"erased\":[0e0,0e0]").count(),
        rows,
        "{clean}"
    );

    let text = recant(&["profile", path, "--core", "--store", "3,0"]);
    assert_eq!(text.code, Exit::Ok, "{}", text.err);
    let line = format!("erased: {} bits ({burns} BURN of 32 bits;", 32 * burns);
    assert!(text.out.contains(&line), "{line}\n{}", text.out);
    assert!(
        text.out.contains("idle contexts stopped (#301)"),
        "{}",
        text.out
    );
}

#[test]
fn profile_core_prices_at_the_params_pick_and_refuses_other_reports() {
    let path = examples_dir().join("memory/burn.rc");
    let path = path.to_str().expect("a UTF-8 path");
    let params = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-energy/params/stage2_1mhz.params"
    );
    let out = ledger_json(path, &["--params", params]);
    assert!(
        out.contains("\"set\":\"stage2-1MHz\",\"label\":\"UNCALIBRATED"),
        "{out}"
    );
    assert!(out.contains("\"hz\":1000000,"), "{out}");

    let both = recant(&["profile", path, "--core", "--energy"]);
    assert_eq!(both.code, Exit::Usage, "{}", both.err);
    assert!(
        both.err.contains("`--energy` and `--core` together"),
        "{}",
        both.err
    );

    let assumed = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-energy/params/assumed.params"
    );
    let not_a_pick = recant(&["profile", path, "--core", "--params", assumed]);
    assert_eq!(not_a_pick.code, Exit::Usage, "{}", not_a_pick.err);
}
