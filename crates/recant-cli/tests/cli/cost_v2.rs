use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const METHODS: &str = "edition \"2027\"\n\nstruct Point { x: u32, y: u32 }\np: Point\ntotal: u32\n\nimpl Point {\n  fn shift(&mut self, dx: &u32) {\n    self.x += dx\n  }\n}\n\nfn pure_helper(a: &u32, out: &mut u32) {\n  out += a\n}\n\nfn main() {\n  cant p.shift(&total);\n  cant pure_helper(&p.x, &mut total)\n}\n";

const METHOD: &str = "Point::shift__p_total";

const XSWAP: &str = "x0 x1\n\nprocedure xswap\n  x0 ^= x1;\n  x1 ^= x0;\n  x0 ^= x1\n\nprocedure main\n  call xswap\n";

const MIXED: &str = "a\nb\nn\nx1\nx2\nprocedure leaky\n  if a == 0 then\n    skip\n  else\n    b += a;\n    burn a\n  fi b == 0\nprocedure fib\n  if n == 0 then\n    x1 += 1;\n    x2 += 1\n  else\n    n -= 1;\n    call fib;\n    x1 += x2;\n    x1 <=> x2\n  fi x1 == x2\nprocedure pure_helper\n  a += b\nprocedure main\n  call fib\n";

const BRANCHY: &str = "u32 a\nu32 b\nu32 y\nu32 out\nprocedure step(u32 n, u32 d, u32 k, u32 result)\n  result ^= (n / d + n % d) << k\nprocedure main\n  requires b != 0\n  ensures a == old(a)\n  with if a != 0 then a -= 1 fi do call step(a, b, y, out) end;\n  call step(a, b, y, out);\n  uncall step(a, b, y, out)\n";

fn cost(file: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec!["cost", file.path().to_str().expect("UTF-8 path")];
    args.extend(flags);
    recant(&args)
}

fn id(file: &Temp) -> String {
    recant_cli::energy_budget::locate(file.path().to_str().expect("UTF-8 path")).0
}

fn json(r: &Ran, code: Exit, assertions: &str) {
    assert_eq!(r.code, code, "{r:?}");
    let script = format!("import sys, json\ns=json.loads(sys.argv[1])\n{assertions}");
    let out = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .output()
        .expect("python3 runs");
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn usage(r: &Ran, want: &str) {
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    assert!(r.err.contains(want), "{want}: {r:?}");
}

#[test]
fn cost_v2_proc_shows_one_procedure_in_every_form() {
    let f = Temp::with("cost-v2-methods.rc", METHODS);
    let all = cost(&f, &[]);
    assert_eq!(all.code, Exit::Ok, "{all:?}");
    assert!(
        all.out.contains("pure_helper__p__x_total  data=1"),
        "{all:?}"
    );
    let human = cost(&f, &["--proc", METHOD]);
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    let rows: Vec<&str> = human.out.lines().filter(|l| l.contains("  aJ ")).collect();
    assert_eq!(rows.len(), 1, "{human:?}");
    assert!(
        rows[0].starts_with(&format!("  {METHOD}  data=1 erased_bits=0")),
        "{human:?}"
    );
    let notes: Vec<&str> = human
        .out
        .lines()
        .filter(|l| l.contains("R-NRG-001"))
        .collect();
    assert_eq!(notes.len(), 2, "{human:?}");
    assert!(
        notes
            .iter()
            .all(|n| n.contains(".rc:8:") || n.contains(".rc:9:")),
        "{human:?}"
    );
    let md = cost(&f, &["--proc", METHOD, "--markdown"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    let table: Vec<&str> = md.out.lines().filter(|l| l.starts_with("| `")).collect();
    assert_eq!(table.len(), 1, "{md:?}");
    assert!(
        table[0].starts_with(&format!("| `{METHOD}` | 1 | 0 | 1 | 0 | 0 | 1 | ")),
        "{md:?}"
    );
    assert_eq!(
        md.out.lines().filter(|l| l.starts_with("- ")).count(),
        2,
        "{md:?}"
    );
    let j = cost(&f, &["--proc", "main", "--json"]);
    json(
        &j,
        Exit::Ok,
        "assert [p['name'] for p in s['procedures']] == ['main']\nassert s['procedures'][0]['worst']['data'] == 2\nassert s['diagnostics'] and all(d['procedure'] == 'main' for d in s['diagnostics'])",
    );
    let unknown = cost(&f, &["--proc", "Point::shift"]);
    usage(
        &unknown,
        &format!("no procedure `Point::shift`; available: main, {METHOD}, pure_helper__p__x_total"),
    );
    usage(
        &cost(&f, &["--proc", ""]),
        "`--proc` needs a procedure name",
    );
    usage(
        &cost(&f, &["--proc", "main", "--proc", "main"]),
        "`--proc` is given twice",
    );
    usage(
        &cost(&f, &["--summary", "--summary"]),
        "`--summary` is given twice",
    );
    usage(
        &cost(&f, &["--zero-burns"]),
        "`cost` takes no flag `--zero-burns`",
    );
    usage(&cost(&f, &["--proc"]), "`--proc` needs a value");
}

#[test]
fn cost_v2_opt_costs_the_optimized_rmir_at_its_places() {
    let f = Temp::with("cost-v2-xswap.rc", XSWAP);
    let plain = cost(&f, &["--proc", "xswap"]);
    assert_eq!(plain.code, Exit::Ok, "{plain:?}");
    assert!(
        plain
            .out
            .contains("  xswap  data=3 erased_bits=0 fanouts=3"),
        "{plain:?}"
    );
    assert!(plain.out.contains(".rc:4: R-NRG-001"), "{plain:?}");
    let opt = cost(&f, &["--opt", "--proc", "xswap"]);
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    assert!(
        opt.out.contains("  xswap  data=1 erased_bits=0 fanouts=0"),
        "{opt:?}"
    );
    assert!(
        opt.out.contains(".rc:xswap block 0 statement 0: R-NRG-001"),
        "{opt:?}"
    );
    assert!(!opt.out.contains(".rc:4:"), "no stale line: {opt:?}");
    let md = cost(&f, &["--opt", "--markdown"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(
        md.out.contains("| `xswap` | 1 | 0 | 0 | 0 | 0 | 1 | "),
        "{md:?}"
    );
    let j = cost(&f, &["--opt", "--json"]);
    json(
        &j,
        Exit::Ok,
        "x = [p for p in s['procedures'] if p['name'] == 'xswap'][0]\nassert x['worst']['data'] == 1\nassert all(d['line'] is None and d['text'] == '' for d in s['diagnostics'])",
    );
}

#[test]
fn cost_v2_opt_checks_in_source_budgets_on_the_optimized_rmir() {
    let budgeted = |n: u32| {
        XSWAP.replace(
            "procedure xswap",
            &format!("#[budget(data <= {n})]\nprocedure xswap"),
        )
    };
    let one = Temp::with("cost-v2-budget-one.rc", &budgeted(1));
    let plain = cost(&one, &["--summary"]);
    assert_eq!(plain.code, Exit::Diagnostics, "{plain:?}");
    assert!(
        plain.out.contains("R-NRG-003 over-budget: `xswap`"),
        "{plain:?}"
    );
    let opt = cost(&one, &["--summary", "--opt"]);
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    let zero = Temp::with("cost-v2-budget-zero.rc", &budgeted(0));
    let opt = cost(&zero, &["--summary", "--opt"]);
    assert_eq!(opt.code, Exit::Diagnostics, "{opt:?}");
    assert!(
        opt.out.contains(
            ":xswap block 0 statement 0: R-NRG-003 over-budget: `xswap` is over its budget data<=0"
        ),
        "{opt:?}"
    );
}

#[test]
fn cost_v2_opt_on_a_lifted_function_has_no_contract_count() {
    let ir = Temp::with("cost-v2-kernels.ll", crate::analyze_lifted::kernels_ir(0));
    let lift = ["--lift", "kernels::chacha20::rounds"];
    let general = "  main  data=841813590064 erased_bits=0 fanouts=549755813936 parks=0 memory=32 control=17179869185 io=0  aJ";
    let plain = cost(&ir, &[&lift[..], &["--summary"]].concat());
    assert_eq!(plain.code, Exit::Ok, "{plain:?}");
    assert!(plain.out.contains("under the entry contract"), "{plain:?}");
    let opt = cost(&ir, &[&lift[..], &["--summary", "--opt"]].concat());
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    assert!(opt.out.contains(general), "{opt:?}");
    assert!(!opt.out.contains("under the entry contract"), "{opt:?}");
    assert!(!opt.out.contains("statements:"), "{opt:?}");
    let j = cost(&ir, &[&lift[..], &["--opt", "--json"]].concat());
    json(
        &j,
        Exit::Ok,
        "m = s['procedures'][0]\nassert m['name'] == 'main' and m['contract'] is None and m['contract_unbounded'] is None\nassert m['worst']['memory'] == 32",
    );
}

#[test]
fn cost_v2_markdown_reports_bounded_unbounded_and_branch_token_programs() {
    let header = "| Procedure | Data | Erased bits | Fanouts | Parks | Memory | Control | Io | aJ range |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n";
    let bounded = Temp::with("cost-v2-md.rc", XSWAP);
    let md = cost(&bounded, &["--markdown"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(
        md.out
            .starts_with(&format!("## Cost: `{}` (aJ CALIBRATED", id(&bounded))),
        "{md:?}"
    );
    assert!(md.out.contains(header), "{md:?}");
    assert!(
        md.out.contains("| `xswap` | 3 | 0 | 3 | 0 | 0 | 1 | 0 | "),
        "{md:?}"
    );
    assert!(md.out.contains("\n### Diagnostics\n\n- "), "{md:?}");
    assert!(!md.out.contains("Branch-token"), "{md:?}");
    let mixed = Temp::with("cost-v2-md-mixed.rc", MIXED);
    let md = cost(&mixed, &["--markdown"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(
        md.out
            .contains("| `fib` | unbounded | — | — | — | — | — | — | — |\n"),
        "{md:?}"
    );
    assert!(
        md.out
            .contains("\nUnbounded:\n\n- `main`: line 26: it calls `fib`"),
        "{md:?}"
    );
    assert!(
        md.out
            .contains("- `fib`: line 19: its self call is unbounded"),
        "{md:?}"
    );
    let branchy = Temp::with("cost-v2-md-branch.rc", BRANCHY);
    let md = cost(&branchy, &["--markdown", "--summary"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(md.out.contains("\nBranch-token word slots: "), "{md:?}");
    assert!(!md.out.contains("### Diagnostics"), "{md:?}");
    usage(
        &cost(&bounded, &["--json", "--markdown"]),
        "`--json` and `--markdown` together",
    );
}

/// The cells of each table line of `md`, a `recant cost --markdown` report.
fn table_cells(md: &str) -> Vec<usize> {
    let cells = |l: &str| l.matches('|').count() - l.matches("\\|").count() - 1;
    md.lines()
        .filter(|l| l.starts_with("| "))
        .map(cells)
        .collect()
}

#[test]
fn cost_v2_markdown_rows_have_the_header_s_cells() {
    let mixed = Temp::with("cost-v2-md-cells.rc", MIXED);
    let spec = examples_dir().join("../..");
    let files = [
        mixed.path().display().to_string(),
        spec.join("lang/io/stream.rc").display().to_string(),
        spec.join("bench/siphash.rc").display().to_string(),
    ];
    for file in &files {
        let md = recant(&["cost", file.as_str(), "--markdown", "--summary"]);
        assert_eq!(md.code, Exit::Ok, "{md:?}");
        let cells = table_cells(&md.out);
        assert!(
            cells.len() >= 3,
            "{file}: a header, a separator, a row: {}",
            md.out
        );
        assert_eq!(cells[0], recant_mir::cost::CLASSES.len() + 2, "{}", md.out);
        assert!(
            cells.iter().all(|n| *n == cells[0]),
            "{file}: {cells:?}\n{}",
            md.out
        );
    }
    let md = recant(&["cost", &files[0], "--markdown", "--summary"]);
    assert!(md.out.contains(" | unbounded | "), "{}", md.out);
}

#[test]
fn cost_v2_summary_drops_statement_notes_and_keeps_refusals() {
    let clean = Temp::with("cost-v2-summary.rc", XSWAP);
    let human = cost(&clean, &["--summary"]);
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    assert!(
        !human.out.contains("R-NRG-001") && !human.out.contains("statements:"),
        "{human:?}"
    );
    assert!(human.out.contains("  xswap  data=3"), "{human:?}");
    let j = cost(&clean, &["--summary", "--json"]);
    json(
        &j,
        Exit::Ok,
        "assert s['diagnostics'] == []\nassert len(s['procedures']) == 2",
    );
    let mixed = Temp::with("cost-v2-summary-mixed.rc", MIXED);
    let human = cost(&mixed, &["--summary", "--zero-burn"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(!human.out.contains("R-NRG-001"), "{human:?}");
    assert!(human.out.contains("statements:\n"), "{human:?}");
    assert!(
        human
            .out
            .contains("R-NRG-002 unbounded: `fib` has no worst case"),
        "{human:?}"
    );
    assert!(
        human.out.contains("R-NRG-003 over-budget: `leaky`"),
        "{human:?}"
    );
    let md = cost(&mixed, &["--summary", "--zero-burn", "--markdown"]);
    assert_eq!(md.code, Exit::Diagnostics, "{md:?}");
    assert!(
        !md.out.contains("R-NRG-001")
            && md.out.contains("R-NRG-002")
            && md.out.contains("R-NRG-003"),
        "{md:?}"
    );
    let j = cost(&mixed, &["--summary", "--zero-burn", "--json"]);
    json(
        &j,
        Exit::Diagnostics,
        "codes = {d['code'] for d in s['diagnostics']}\nassert codes == {'R-NRG-002', 'R-NRG-003'}, codes",
    );
}

#[test]
fn cost_v2_zero_burn_gates_each_selected_procedure() {
    let clean = Temp::with("cost-v2-zero.rc", XSWAP);
    let ok = cost(&clean, &["--zero-burn"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    assert!(!ok.out.contains("R-NRG-003"), "{ok:?}");
    let mixed = Temp::with("cost-v2-zero-mixed.rc", MIXED);
    let all = cost(&mixed, &["--zero-burn", "--summary"]);
    assert_eq!(all.code, Exit::Diagnostics, "{all:?}");
    let burn = ".rc:11: R-NRG-003 over-budget: `leaky` is over its budget erased_bits<=0 (--zero-burn): this statement takes erased_bits to 32";
    assert!(all.out.contains(burn), "{all:?}");
    assert!(
        all.out
            .contains("`main` has a budget (--zero-burn) and no worst case"),
        "{all:?}"
    );
    assert!(!all.out.contains("--zero-burn:0"), "{all:?}");
    let helper = cost(&mixed, &["--zero-burn", "--proc", "pure_helper"]);
    assert_eq!(
        helper.code,
        Exit::Ok,
        "main and leaky are not selected: {helper:?}"
    );
    assert!(
        !helper.out.contains("R-NRG-002") && !helper.out.contains("R-NRG-003"),
        "{helper:?}"
    );
    let leaky = cost(&mixed, &["--zero-burn", "--proc", "leaky", "--summary"]);
    assert_eq!(leaky.code, Exit::Diagnostics, "{leaky:?}");
    assert!(
        leaky.out.contains(burn) && !leaky.out.contains("`main`"),
        "{leaky:?}"
    );
    let main = cost(&mixed, &["--zero-burn", "--proc", "main", "--json"]);
    json(
        &main,
        Exit::Diagnostics,
        "errs = [d for d in s['diagnostics'] if d['severity'] == 'error']\nassert [(d['code'], d['procedure']) for d in errs] == [('R-NRG-002', 'main')], errs",
    );
    let without = cost(&mixed, &["--summary"]);
    assert_eq!(without.code, Exit::Ok, "{without:?}");
}

#[test]
fn cost_v2_zero_burn_with_budget_files_and_proc() {
    let mixed = Temp::with("cost-v2-budgets.rc", MIXED);
    let file = id(&mixed);
    let b = Temp::with(
        "cost-v2.budgets",
        &format!("{file} pure_helper data<=0\n{file} leaky data<=0\n"),
    );
    let bp = b.path().to_str().expect("UTF-8 path");
    let helper = cost(
        &mixed,
        &[
            "--budgets",
            bp,
            "--zero-burn",
            "--proc",
            "pure_helper",
            "--summary",
        ],
    );
    assert_eq!(helper.code, Exit::Diagnostics, "{helper:?}");
    assert!(
        helper
            .out
            .contains("`pure_helper` is over its budget data<=0 ("),
        "{helper:?}"
    );
    assert!(
        helper.out.contains(":1): this statement takes data to 1"),
        "{helper:?}"
    );
    assert!(!helper.out.contains("`leaky`"), "{helper:?}");
    let only = Temp::with("cost-v2-leaky.budgets", &format!("{file} leaky data<=0\n"));
    let op = only.path().to_str().expect("UTF-8 path");
    let helper = cost(
        &mixed,
        &["--budgets", op, "--zero-burn", "--proc", "pure_helper"],
    );
    assert_eq!(
        helper.code,
        Exit::Ok,
        "leaky's refusal is not shown: {helper:?}"
    );
    let leaky = cost(
        &mixed,
        &[
            "--budgets",
            op,
            "--zero-burn",
            "--proc",
            "leaky",
            "--summary",
        ],
    );
    assert_eq!(leaky.code, Exit::Diagnostics, "{leaky:?}");
    assert!(
        leaky.out.contains("over its budget data<=0 (") && leaky.out.contains("(--zero-burn)"),
        "{leaky:?}"
    );
    let typo = Temp::with(
        "cost-v2-typo.budgets",
        &format!("{file} pure_helpr data<=9\n"),
    );
    let tp = typo.path().to_str().expect("UTF-8 path");
    let r = cost(
        &mixed,
        &["--budgets", tp, "--zero-burn", "--proc", "pure_helper"],
    );
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
    assert!(r.err.contains("has no procedure `pure_helpr`"), "{r:?}");
}

#[test]
fn cost_v2_flags_in_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(
        help.out
            .contains("recant cost FILE [--lift FUNC] [--json | --markdown]"),
        "{help:?}"
    );
    assert!(
        help.out
            .contains("[--opt] [--proc NAME] [--summary] [--zero-burn]"),
        "{help:?}"
    );
    let man = recant(&["man"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    let text = man.out.replace("\\-", "-");
    for want in [".B --zero-burn", ".B --summary", ".BI --proc \" VALUE\""] {
        assert!(text.contains(want), "{want}: {man:?}");
    }
    for (shell, want) in [
        (
            "bash",
            "--lift --json --markdown --budgets --params --opt --proc --summary --zero-burn\"",
        ),
        ("zsh", "'--zero-burn[Refuse each selected procedure"),
        ("fish", "from cost' -l zero-burn -d"),
    ] {
        let r = recant(&["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(want), "{shell}: {r:?}");
    }
}
