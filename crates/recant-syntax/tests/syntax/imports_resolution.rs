//! Real-file integration tests for multi-file `import "path.rc"` resolution and hygiene.

use crate::check_harness::{TempDir, parse_temp};
use recant_ast::diag::Code;
use recant_syntax::contracts;
use recant_syntax::parse;
use recant_syntax::print::print;
use recant_syntax::render::{human_all, json_all};
use std::path::PathBuf;

#[test]
fn real_q16_import_example_reuses_stdlib_and_prunes_unused() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/q16_import.rc");
    let src = std::fs::read_to_string(&path).expect("read q16_import.rc");
    let c = contracts::parse_file(&path, &src).expect("q16_import.rc parses and checks");
    let vars: Vec<&str> = c.program.vars.iter().map(|v| v.text.as_str()).collect();
    // 7 root words + 3 reachable imported slots (mid, lo, hi); q16_sat.rc's
    // test globals (x, y, sum, diff, prod) are NOT imported.
    assert_eq!(
        vars,
        [
            "a",
            "b",
            "c",
            "ab__val",
            "ab__ovf",
            "total__val",
            "total__ovf",
            "mid",
            "lo",
            "hi"
        ]
    );
    // q16_sub was never called so it is pruned.
    let proc_names: Vec<&str> = c
        .program
        .procs
        .iter()
        .map(|p| p.name.text.as_str())
        .collect();
    assert!(
        proc_names.iter().any(|p| p.starts_with("q16_mul__")),
        "{proc_names:?}"
    );
    assert!(
        proc_names.iter().any(|p| p.starts_with("q16_add__")),
        "{proc_names:?}"
    );
    assert!(
        !proc_names.iter().any(|p| p.starts_with("q16_sub")),
        "{proc_names:?}"
    );
    // Only root file's contract (`main`) is recorded, and its Subject builds cleanly.
    assert_eq!(c.contracts.len(), 1);
    assert_eq!(c.contracts[0].proc.text, "main");
    let sub = c.subject(&c.contracts[0]).expect("subject builds");
    assert_eq!(sub.zero, vec![7, 8, 9]);

    // Printed core output is standalone and round-trips through string-only `parse`.
    let printed = print(&c.program);
    let reparsed = parse(&printed).expect("printed core program reparses");
    assert_eq!(c.program.unspanned(), reparsed.unspanned());
}

#[test]
fn pure_header_library_with_no_procedures() {
    let dir = TempDir::new("header");
    dir.write(
        "defs.rc",
        "const WIDTH = 4\nconst SHIFT = 2\nstruct Pair { lo, hi }\n",
    );
    let app = dir.write(
        "app.rc",
        "import \"defs.rc\"\n\
         struct Pair p\n\
         array buf[WIDTH]\n\
         procedure main\n\
           for i = 0 to SHIFT do\n\
             p.lo ^= buf[i]\n\
           rof;\n\
           p.hi += p.lo << SHIFT\n",
    );
    let prog = parse_temp(&app).expect("header-only library parses");
    let vars: Vec<&str> = prog.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["p__lo", "p__hi", "i"]);
}

#[test]
fn transitive_nested_relative_and_diamond_imports() {
    let dir = TempDir::new("diamond");
    dir.write(
        "common/base.rc",
        "const K = 3\n\
         struct Box { v }\n\
         procedure bump(struct Box b)\n\
           b.v += K\n",
    );
    dir.write(
        "sub/left.rc",
        "import \"../common/base.rc\"\n\
         const K_LEFT = K\n\
         procedure add_left(struct Box b)\n\
           call bump(b);\n\
           b.v += K_LEFT\n",
    );
    dir.write(
        "sub/right.rc",
        "import \"../common/base.rc\"\n\
         procedure add_right(struct Box b)\n\
           call bump(b)\n",
    );
    let app = dir.write(
        "app.rc",
        "import \"sub/left.rc\"\n\
         import \"sub/right.rc\"\n\
         import \"./common/base.rc\"\n\
         struct Box out\n\
         procedure main\n\
           call add_left(out);\n\
           call add_right(out)\n",
    );
    let prog = parse_temp(&app).expect("diamond imports deduplicate cleanly");
    assert_eq!(prog.vars.len(), 1);
    assert_eq!(prog.vars[0].text, "out__v");
}

#[test]
fn hygiene_avoids_cross_module_param_and_local_collisions_and_prunes_dead_slots() {
    let dir = TempDir::new("hygiene");
    dir.write(
        "lib.rc",
        "priv_global\n\
         procedure used(a, b)\n\
           local tmp = a + 1 do\n\
             b += tmp\n\
           delocal tmp = a + 1\n\
         procedure unused_with_slot(z)\n\
           local dead_slot = z do\n\
             z += 1\n\
           delocal dead_slot = z - 1\n\
         procedure unused_global_touch\n\
           priv_global += 1\n\
         procedure main\n\
           priv_global += 2\n",
    );
    let app = dir.write(
        "app.rc",
        "import \"lib.rc\"\n\
         a b tmp\n\
         procedure main\n\
           local tmp_inner = tmp do\n\
             call used(a, b)\n\
           delocal tmp_inner = tmp\n",
    );
    let prog = parse_temp(&app).expect("hygienic import succeeds");
    let vars: Vec<&str> = prog.vars.iter().map(|v| v.text.as_str()).collect();
    // `lib.rc`'s `tmp` gets `tmp_1` (avoiding root's `tmp`); `dead_slot` is pruned.
    assert_eq!(vars, ["a", "b", "tmp", "tmp_1", "tmp_inner"]);
}

#[test]
fn imported_deny_attribute_is_preserved() {
    let dir = TempDir::new("attrs");
    dir.write(
        "lib.rc",
        "#[deny(thermodynamic_loss)]\n\
         procedure guarded(x)\n\
           x += 1\n",
    );
    let app = dir.write(
        "app.rc",
        "import \"lib.rc\"\n\
         v\n\
         procedure main\n\
           call guarded(v)\n",
    );
    let src = std::fs::read_to_string(&app).expect("read app");
    let c = contracts::parse_file(&app, &src).expect("parses");
    assert_eq!(c.denied.len(), 1);
    assert_eq!(c.denied[0].text, "guarded");
}

#[test]
fn string_only_parse_rejects_import_with_code_import() {
    let src = "import \"q16_sat.rc\"\nx\nprocedure main\n  x += 1\n";
    let ds = parse(src).expect_err("parse without file path fails");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Import);
    assert!(ds[0].message.contains("parse_file"), "{}", ds[0]);
    assert!(human_all(&ds, src).contains("1:1: R-WF-025 import:"));
    assert!(json_all(&ds, src).contains("\"R-WF-025\""));
}

#[test]
fn rejects_empty_absolute_missing_and_cyclic_imports() {
    let dir = TempDir::new("errors");

    let empty = dir.write("empty.rc", "import \"\"\nx\nprocedure main\n  skip\n");
    let ds = parse_temp(&empty).expect_err("empty path rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(ds[0].message.contains("cannot be empty"), "{}", ds[0]);

    let abs = dir.write(
        "abs.rc",
        "import \"/etc/hosts\"\nx\nprocedure main\n  skip\n",
    );
    let ds = parse_temp(&abs).expect_err("absolute path rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(ds[0].message.contains("must be relative"), "{}", ds[0]);

    let missing = dir.write("miss.rc", "import \"nope.rc\"\nx\nprocedure main\n  skip\n");
    let ds = parse_temp(&missing).expect_err("missing file rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(
        ds[0].message.contains("cannot read imported file"),
        "{}",
        ds[0]
    );

    let self_cyc = dir.write("self.rc", "import \"self.rc\"\nx\nprocedure main\n  skip\n");
    let ds = parse_temp(&self_cyc).expect_err("self-import cycle rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(ds[0].message.contains("import cycle"), "{}", ds[0]);

    dir.write("b.rc", "import \"c.rc\"\nconst B = 1\n");
    dir.write("c.rc", "import \"a.rc\"\nconst C = 2\n");
    let a = dir.write("a.rc", "import \"b.rc\"\nx\nprocedure main\n  skip\n");
    let ds = parse_temp(&a).expect_err("indirect cycle rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(ds[0].message.contains("import cycle"), "{}", ds[0]);
}
