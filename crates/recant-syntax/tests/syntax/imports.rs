//! Real-file integration tests for multi-file `import "path.rc"` (#1023).

use recant_ast::diag::Code;
use recant_syntax::contracts;
use recant_syntax::print::print;
use recant_syntax::render::{human_all, json_all};
use recant_syntax::{parse, parse_file_checked};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(super) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(super) fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("recant-imports-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir { path: dir }
    }

    pub(super) fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&full, content).expect("write temp rc file");
        full
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn parse_temp(path: &Path) -> Result<recant_ast::ast::Program, Vec<recant_ast::diag::Diagnostic>> {
    let src = std::fs::read_to_string(path).expect("read temp file");
    parse_file_checked(path, &src)
}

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

#[test]
fn rejects_imported_global_capture_sibling_leak_and_body_errors() {
    let dir = TempDir::new("isolation");

    // 1. Imported procedure cannot capture root's global variable.
    dir.write("leak.rc", "procedure touch(x)\n  x += hidden\n");
    let app1 = dir.write(
        "app1.rc",
        "import \"leak.rc\"\nhidden y\nprocedure main\n  call touch(y)\n",
    );
    let ds = parse_temp(&app1).expect_err("global capture rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Undeclared);
    assert!(
        ds[0].message.contains("in imported file `leak.rc` (2:8)"),
        "{}",
        ds[0]
    );

    // 2. Sibling module cannot call another sibling's procedure without importing it.
    dir.write("s1.rc", "procedure helper(x)\n  x += 1\n");
    dir.write("s2.rc", "procedure caller(x)\n  call helper(x)\n");
    let app2 = dir.write(
        "app2.rc",
        "import \"s1.rc\"\nimport \"s2.rc\"\ny\nprocedure main\n  call caller(y)\n",
    );
    let ds = parse_temp(&app2).expect_err("sibling leak rejected");
    assert_eq!(ds[0].code, Code::UnknownProcedure);
    assert!(
        ds[0].message.contains("in imported file `s2.rc` (2:8)"),
        "{}",
        ds[0]
    );

    // 3. Self-update inside imported procedure reports imported file's line:col once.
    dir.write("bad.rc", "procedure self_upd(x)\n  x += x\n");
    let app3 = dir.write(
        "app3.rc",
        "import \"bad.rc\"\ny\nprocedure main\n  call self_upd(y)\n",
    );
    let ds = parse_temp(&app3).expect_err("imported self-update rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::SelfUpdate);
    assert!(
        ds[0].message.contains("in imported file `bad.rc` (2:8)"),
        "{}",
        ds[0]
    );

    // 4. Syntax error inside imported file reports imported file's line:col anchored to root.
    dir.write("syn.rc", "procedure broken(x)\n  x +=\n");
    let app4 = dir.write(
        "app4.rc",
        "import \"syn.rc\"\ny\nprocedure main\n  call broken(y)\n",
    );
    let src4 = std::fs::read_to_string(&app4).expect("read app4");
    let ds = parse_file_checked(&app4, &src4).expect_err("imported syntax error rejected");
    assert_eq!(ds[0].code, Code::Syntax);
    assert!(
        ds[0].message.contains("in imported file `syn.rc`"),
        "{}",
        ds[0]
    );
    assert!(human_all(&ds, &src4).starts_with("1:1: R-SYN-001 syntax:"));
}

#[test]
fn rejects_duplicate_exports_across_modules_and_root() {
    let dir = TempDir::new("dups");
    dir.write(
        "m1.rc",
        "const DUP = 1\nstruct S { a }\nprocedure p(x)\n  x += 1\n",
    );
    dir.write(
        "m2.rc",
        "const DUP = 2\nstruct S { b }\nprocedure p(x)\n  x += 2\n",
    );
    let app = dir.write(
        "app.rc",
        "import \"m1.rc\"\nimport \"m2.rc\"\ny\nprocedure main\n  call p(y)\n",
    );
    let ds = parse_temp(&app).expect_err("cross-module duplicates rejected");
    assert_eq!(ds.len(), 3, "{ds:?}");
    assert!(ds.iter().all(|d| d.code == Code::Duplicate));

    let collide = dir.write(
        "collide.rc",
        "import \"m1.rc\"\nconst DUP = 9\ny\nprocedure p(x)\n  x += 3\nprocedure main\n  call p(y)\n",
    );
    let ds = parse_temp(&collide).expect_err("root/import duplicates rejected");
    assert_eq!(ds.len(), 2, "{ds:?}");
    assert!(ds.iter().all(|d| d.code == Code::Duplicate));
}

#[test]
fn validates_imported_contracts_calls_header_errors_and_relative_paths() {
    let dir = TempDir::new("round1");

    // M1: malformed contract in a reachable imported procedure is diagnosed with file:line:col.
    dir.write(
        "lib/bad_contract.rc",
        "procedure inc(x)\n  requires x = 5\n  x += 1\n",
    );
    let c_app = dir.write(
        "c_app.rc",
        "import \"lib/bad_contract.rc\"\nv\nprocedure main\n  call inc(v)\n",
    );
    let ds = parse_temp(&c_app).expect_err("imported contract error rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::ContractEffect);
    assert!(
        ds[0]
            .message
            .contains("in imported file `lib/bad_contract.rc` (2:12)"),
        "{}",
        ds[0]
    );

    // M2: arity and L2 aliasing errors inside imported procedures carry imported file and line:col.
    dir.write(
        "lib/ar.rc",
        "procedure other(x)\n  x += 1\nprocedure bad(a)\n  call other(a, a)\n",
    );
    let ar_app = dir.write(
        "ar_app.rc",
        "import \"lib/ar.rc\"\nv\nprocedure main\n  call bad(v)\n",
    );
    let ds = parse_temp(&ar_app).expect_err("imported arity error rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::WrongArity);
    assert!(
        ds[0].message.contains("in imported file `lib/ar.rc` (4:3)"),
        "{}",
        ds[0]
    );

    dir.write(
        "lib/alias.rc",
        "procedure pair(x, y)\n  x += y\nprocedure bad_alias(a)\n  call pair(a, a)\n",
    );
    let al_app = dir.write(
        "al_app.rc",
        "import \"lib/alias.rc\"\nv\nprocedure main\n  call bad_alias(v)\n",
    );
    let ds = parse_temp(&al_app).expect_err("imported aliasing error rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0]
            .message
            .contains("in imported file `lib/alias.rc` (4:16)"),
        "{}",
        ds[0]
    );

    // Undeclared call argument inside an imported procedure reports one R-WF-003, not two.
    dir.write(
        "lib/undef_arg.rc",
        "procedure two(x, y)\n  x += y\nprocedure bad_arg(a)\n  call two(a, zz)\n",
    );
    let ua_app = dir.write(
        "ua_app.rc",
        "import \"lib/undef_arg.rc\"\nv\nprocedure main\n  call bad_arg(v)\n",
    );
    let ds = parse_temp(&ua_app).expect_err("undeclared call arg rejected once");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Undeclared);
    assert!(
        ds[0]
            .message
            .contains("in imported file `lib/undef_arg.rc` (4:15)"),
        "{}",
        ds[0]
    );

    // Minor #1: broken declaration-only header library gives exact syntax/lex diagnostics.
    dir.write("lib/broken_hdr.rc", "const A = 1\nconst B =\n");
    let hdr_app = dir.write(
        "hdr_app.rc",
        "import \"lib/broken_hdr.rc\"\nv\nprocedure main\n  v += 1\n",
    );
    let ds = parse_temp(&hdr_app).expect_err("broken header rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Syntax);
    assert!(
        ds[0]
            .message
            .contains("in imported file `lib/broken_hdr.rc`")
            && ds[0]
                .message
                .contains("identifier or number, found the end of input"),
        "{}",
        ds[0]
    );

    dir.write("lib/bad_lex_hdr.rc", "const A = 0x1z\n");
    let lex_app = dir.write(
        "lex_app.rc",
        "import \"lib/bad_lex_hdr.rc\"\nv\nprocedure main\n  v += 1\n",
    );
    let ds = parse_temp(&lex_app).expect_err("header lexical error rejected");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::BadLiteral);
    assert!(
        ds[0]
            .message
            .contains("in imported file `lib/bad_lex_hdr.rc` (1:11)"),
        "{}",
        ds[0]
    );

    // Minor #5: cycle chains and same-basename files across directories are disambiguated.
    dir.write("cyc/ca.rc", "import \"cb.rc\"\nconst CA = 1\n");
    dir.write("cyc/cb.rc", "import \"ca.rc\"\nconst CB = 2\n");
    let cyc_app = dir.write(
        "cyc_app.rc",
        "import \"cyc/ca.rc\"\nv\nprocedure main\n  v += 1\n",
    );
    let ds = parse_temp(&cyc_app).expect_err("nested cycle rejected");
    assert_eq!(ds[0].code, Code::Import);
    assert!(
        ds[0]
            .message
            .contains("cyc/ca.rc -> cyc/cb.rc -> cyc/ca.rc"),
        "{}",
        ds[0]
    );
}

#[test]
fn imported_private_slots_cannot_leak_into_root_and_const_proc_collisions_are_refused() {
    let dir = TempDir::new("slot_leak_and_collision");
    dir.write(
        "lib.rc",
        "procedure helper\n  local hidden = 0 do skip delocal hidden = 0\n",
    );

    // 1. Direct write to an imported procedure's private local slot is refused.
    let direct = dir.write(
        "direct.rc",
        "import \"lib.rc\"\nprocedure main\n  call helper;\n  hidden += 1\n",
    );
    let ds = parse_temp(&direct).expect_err("root access to imported slot refused");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::Undeclared && d.message.contains("`hidden`")),
        "{ds:?}"
    );

    // 2. Passing an imported private slot twice to a 2-param proc cannot bypass L2.
    let alias = dir.write(
        "alias.rc",
        "import \"lib.rc\"\nprocedure pair(a, b)\n  a += 1; b += 2\nprocedure main\n  call helper;\n  call pair(hidden, hidden)\n",
    );
    let ds = parse_temp(&alias).expect_err("imported slot alias bypass refused");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::Undeclared && d.message.contains("`hidden`")),
        "{ds:?}"
    );

    // 3. Using an imported private slot in omitted `fi` (L1) or `with let` (L6) is refused.
    let l1_l6 = dir.write(
        "l1_l6.rc",
        "import \"lib.rc\"\nprocedure main\n  call helper;\n  if hidden == 0 then hidden += 1 fi;\n  with let t = hidden do hidden += 1 end\n",
    );
    let ds = parse_temp(&l1_l6).expect_err("imported slot L1/L6 bypass refused");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::Undeclared && d.message.contains("`hidden`")),
        "{ds:?}"
    );

    // 4. Root `const` or `struct` type colliding with a reachable imported procedure is R-WF-001.
    let const_col = dir.write(
        "const_col.rc",
        "import \"lib.rc\"\nconst helper = 3\nprocedure main\n  call helper\n",
    );
    let ds = parse_temp(&const_col).expect_err("const vs imported proc collision refused");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::Duplicate && d.message.contains("`helper`")),
        "{ds:?}"
    );

    let struct_col = dir.write(
        "struct_col.rc",
        "import \"lib.rc\"\nstruct helper { a }\nprocedure main\n  call helper\n",
    );
    let ds = parse_temp(&struct_col).expect_err("struct vs imported proc collision refused");
    assert!(
        ds.iter()
            .any(|d| d.code == Code::Duplicate && d.message.contains("`helper`")),
        "{ds:?}"
    );
}

#[test]
fn import_keys_and_virtual_paths_preserve_untraversable_hops_and_dir_markers() {
    use recant_syntax::contracts::{ParseFileOptions, parse_file_configured};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = TempDir::new("import_key_collisions");
    let lib_path = dir.write("vendor/lib.rc", "edition \"2027\"\nconst STEP: u32 = 1\n");
    let lib_canon = std::fs::canonicalize(&lib_path).expect("canonicalize lib");
    dir.write("regular.txt", "not a dir\n");
    dir.write(
        "recant.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = \"vendor\"\n",
    );
    std::fs::create_dir_all(dir.path.join("src")).expect("create src");
    std::fs::create_dir_all(dir.path.join("sub")).expect("create sub");

    let bad_spellings = [
        "./missing/../../vendor/lib.rc",
        "../vendor/lib.rc/.",
        "../vendor/lib.rc/",
        "../vendor/lib.rc/../lib.rc",
        "../regular.txt/../vendor/lib.rc",
    ];
    for bad in bad_spellings {
        let valid_first = dir.write(
            "src/valid_first.rc",
            &format!(
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"{bad}\" as A\nx: u32\nfn main() {{ x += A::STEP + B::STEP }}\n"
            ),
        );
        let ds = parse_temp(&valid_first)
            .err()
            .unwrap_or_else(|| panic!("valid-first must reject {bad}"));
        assert!(
            ds.iter().any(|d| d.code == Code::Import),
            "valid-first {bad}: {ds:?}"
        );

        let invalid_first = dir.write(
            "src/invalid_first.rc",
            &format!(
                "edition \"2027\"\nimport \"{bad}\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() {{ x += B::STEP }}\n"
            ),
        );
        let read_fs = |p: &std::path::Path| std::fs::read_to_string(p);
        let opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: None,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        let src = std::fs::read_to_string(&invalid_first).expect("read invalid_first");
        let err = parse_file_configured(&invalid_first, &src, &opts)
            .err()
            .unwrap_or_else(|| panic!("invalid-first must reject {bad}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "invalid-first {bad} must not poison valid import: {:?}",
            err.diagnostics
        );
        assert!(
            !err.imports.read_errors().contains_key(&lib_canon),
            "read_errors must not contain valid lib for {bad}: {:?}",
            err.imports.read_errors()
        );
        assert!(
            err.imports.by_key().contains_key(&lib_canon),
            "valid lib must load cleanly alongside {bad}"
        );
        assert!(
            err.imports.read(&dir.path.join("src").join(bad)).is_err(),
            "ImportSnapshot::read must reject {bad}"
        );
    }

    let absent_opens = AtomicUsize::new(0);
    let counting_read = |p: &std::path::Path| {
        if p.file_name().and_then(|n| n.to_str()) == Some("absent.rc") {
            absent_opens.fetch_add(1, Ordering::Relaxed);
        }
        std::fs::read_to_string(p)
    };
    let absent_src = "edition \"2027\"\nimport \"../vendor/absent.rc\" as A\nimport \"../sub/../vendor/absent.rc\" as B\nx: u32\nfn main() { x += 1 }\n";
    let absent_file = dir.write("src/absent_user.rc", absent_src);
    let opts = ParseFileOptions {
        read: &counting_read,
        has_virtual: None,
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let err = parse_file_configured(&absent_file, absent_src, &opts)
        .err()
        .expect("missing import must fail");
    assert_eq!(
        absent_opens.load(Ordering::Relaxed),
        1,
        "repeated traversable missing import must open once"
    );
    assert!(
        err.imports
            .read_errors()
            .contains_key(&dir.path.canonicalize().unwrap().join("vendor/absent.rc")),
        "missing import key: {:?}",
        err.imports.read_errors()
    );

    let virtual_path = dir.path.join("dir/new/virtual.rc");
    let read_fs = |p: &std::path::Path| std::fs::read_to_string(p);
    let virt_opts = ParseFileOptions {
        read: &read_fs,
        has_virtual: None,
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let virt_ok_src = "edition \"2027\"\nimport \"../../vendor/lib.rc\" as L\nx: u32\nfn main() { x += L::STEP }\n";
    parse_file_configured(&virtual_path, virt_ok_src, &virt_opts)
        .map_err(|e| e.diagnostics)
        .expect("valid relative import from absent virtual directory must pass");
    for bad in [
        "../../missing/../vendor/lib.rc",
        "../../regular.txt/../vendor/lib.rc",
        "../../vendor/lib.rc/.",
        "../../vendor/lib.rc/",
    ] {
        let valid_first = format!(
            "edition \"2027\"\nimport \"../../vendor/lib.rc\" as B\nimport \"{bad}\" as A\nx: u32\nfn main() {{ x += A::STEP + B::STEP }}\n"
        );
        let err = parse_file_configured(&virtual_path, &valid_first, &virt_opts)
            .err()
            .unwrap_or_else(|| panic!("absent virtual dir valid-first must reject {bad}"));
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "absent virtual dir valid-first {bad}: {:?}",
            err.diagnostics
        );

        let invalid_first = format!(
            "edition \"2027\"\nimport \"{bad}\" as A\nimport \"../../vendor/lib.rc\" as B\nx: u32\nfn main() {{ x += B::STEP }}\n"
        );
        let err = parse_file_configured(&virtual_path, &invalid_first, &virt_opts)
            .err()
            .unwrap_or_else(|| panic!("absent virtual dir invalid-first must reject {bad}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "absent virtual dir invalid-first {bad} must not poison valid import: {:?}",
            err.diagnostics
        );
        assert!(
            err.imports.by_key().contains_key(&lib_canon),
            "absent virtual dir invalid-first {bad} must still load valid lib"
        );
        assert!(
            !err.imports.read_errors().contains_key(&lib_canon),
            "absent virtual dir invalid-first {bad} must not poison read_errors"
        );
    }
    let self_cycle_src =
        "edition \"2027\"\nimport \"../new/virtual.rc\" as S\nx: u32\nfn main() { x += 1 }\n";
    let cycle_err = parse_file_configured(&virtual_path, self_cycle_src, &virt_opts)
        .err()
        .expect("self-cycle in absent virtual dir must fail");
    assert!(
        cycle_err
            .diagnostics
            .iter()
            .any(|d| d.code == Code::Import && d.message.contains("import cycle")),
        "self-cycle diagnostics: {:?}",
        cycle_err.diagnostics
    );

    let overlay_reads = AtomicUsize::new(0);
    let open_rel = dir.path.join("./vendor/open.rc");
    let open_abs = dir.path.join("vendor/open.rc");
    let overlay_reader = |p: &std::path::Path| {
        overlay_reads.fetch_add(1, Ordering::Relaxed);
        if p == open_rel || p == open_abs {
            Ok("edition \"2027\"\nconst STEP: u32 = 4\n".to_owned())
        } else {
            std::fs::read_to_string(p)
        }
    };
    let overlay_caller = dir.path.join("overlay_caller.rc");
    for (has_main, stub, keep_orig) in [
        (true, None, false),
        (false, Some("\nfn main() {}\n"), false),
    ] {
        for bad_rel in ["./vendor/open.rc/.", "./vendor/open.rc/", ".", ".."] {
            let src = if has_main {
                format!(
                    "edition \"2027\"\nimport \"{bad_rel}\" as M\nx: u32\nfn main() {{ x += M::STEP }}\n"
                )
            } else {
                format!("edition \"2027\"\nimport \"{bad_rel}\" as M\nconst GOT: u32 = M::STEP\n")
            };
            let opts = ParseFileOptions {
                read: &overlay_reader,
                has_virtual: None,
                manifest: None,
                known_manifests: &[],
                capture_layout: false,
                capture_doc: false,
                library_stub: stub,
                keep_orig_err: keep_orig,
            };
            let err = parse_file_configured(&overlay_caller, &src, &opts)
                .err()
                .unwrap_or_else(|| panic!("overlay reader must reject {bad_rel}"));
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "overlay {bad_rel}: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports.by_path().is_empty() && err.imports.by_key().is_empty(),
                "overlay {bad_rel} must not populate snapshot"
            );
        }
    }
    assert_eq!(
        overlay_reads.load(Ordering::Relaxed),
        0,
        "directory-marked relative imports must fail before calling overlay reader"
    );

    #[cfg(unix)]
    {
        dir.write(
            "real/vendor/lib.rc",
            "edition \"2027\"\nconst STEP: u32 = 9\n",
        );
        std::os::unix::fs::symlink(
            dir.path.join("real/missing-dest"),
            dir.path.join("dangling"),
        )
        .expect("create dangling symlink");
        let dangling_virtual = dir.path.join("dangling/new/virtual.rc");
        let dangling_src = "edition \"2027\"\nimport \"../../vendor/lib.rc\" as L\nconst GOT: u32 = L::STEP\nx: u32\nfn main() { x += GOT }\n";
        let err = parse_file_configured(&dangling_virtual, dangling_src, &virt_opts)
            .err()
            .expect("dangling symlink virtual source must reject ../../vendor/lib.rc");
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "dangling symlink diagnostics: {:?}",
            err.diagnostics
        );

        std::fs::create_dir_all(dir.path.join("real/missing-dest"))
            .expect("create symlink target dir");
        let doc_opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: None,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: true,
            library_stub: None,
            keep_orig_err: false,
        };
        let parsed = parse_file_configured(&dangling_virtual, dangling_src, &doc_opts)
            .map_err(|e| e.diagnostics)
            .expect("creating symlink target dir must resolve real/vendor/lib.rc");
        let surface = parsed.doc_surface.expect("doc surface captured");
        assert_eq!(
            surface.const_values.get("GOT").map(String::as_str),
            Some("9"),
            "must resolve real/vendor/lib.rc (STEP=9), got {:?}",
            surface.const_values
        );

        std::os::unix::fs::symlink(dir.path.join("absent-target"), dir.path.join("broken"))
            .expect("create broken symlink");
        let broken_root = dir.path.join("broken/../vendor/lib.rc");
        let broken_root_src =
            "edition \"2027\"\nimport \"pkg/lib.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
        let broken_root_opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: Some(
                recant_syntax::manifest::Manifest::discover(&dir.path)
                    .expect("discover root manifest"),
            ),
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        parse_file_configured(&broken_root, broken_root_src, &broken_root_opts)
            .map_err(|e| e.diagnostics)
            .expect("dangling-symlink virtual root must not false-cycle with pkg/lib.rc");

        use std::os::unix::fs::PermissionsExt;
        struct RestoreMode(std::path::PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        let unsearchable = dir.path.join("unsearchable");
        std::fs::create_dir_all(&unsearchable).expect("create unsearchable dir");
        std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000 unsearchable");
        let _restore = RestoreMode(unsearchable.clone());
        if std::fs::read_to_string(dir.path.join("unsearchable/../vendor/lib.rc")).is_err() {
            let valid_first = dir.write(
                "src/unsearchable_valid_first.rc",
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"../unsearchable/../vendor/lib.rc\" as A\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            );
            let src = std::fs::read_to_string(&valid_first).expect("read valid_first");
            let err = parse_file_configured(&valid_first, &src, &virt_opts)
                .err()
                .expect("valid-first must reject unsearchable/../vendor/lib.rc");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "unsearchable valid-first: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports
                    .read(&dir.path.join("src/../unsearchable/../vendor/lib.rc"))
                    .is_err(),
                "ImportSnapshot::read must reject unsearchable/../vendor/lib.rc"
            );

            let invalid_first = dir.write(
                "src/unsearchable_invalid_first.rc",
                "edition \"2027\"\nimport \"../unsearchable/../vendor/lib.rc\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() { x += B::STEP }\n",
            );
            let src = std::fs::read_to_string(&invalid_first).expect("read invalid_first");
            let err = parse_file_configured(&invalid_first, &src, &virt_opts)
                .err()
                .expect("invalid-first must reject unsearchable/../vendor/lib.rc");
            let import_errs: Vec<_> = err
                .diagnostics
                .iter()
                .filter(|d| d.code == Code::Import)
                .collect();
            assert_eq!(
                import_errs.len(),
                1,
                "unsearchable invalid-first must not poison valid import: {:?}",
                err.diagnostics
            );
            assert!(err.imports.by_key().contains_key(&lib_canon));
            assert!(!err.imports.read_errors().contains_key(&lib_canon));

            let virt_unsearchable = "edition \"2027\"\nimport \"../../unsearchable/../vendor/lib.rc\" as A\nx: u32\nfn main() { x += A::STEP }\n";
            let err = parse_file_configured(&virtual_path, virt_unsearchable, &virt_opts)
                .err()
                .expect("absent virtual source must reject ../../unsearchable/../vendor/lib.rc");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "virtual unsearchable: {:?}",
                err.diagnostics
            );

            let pkg_unsearchable_link = dir.path.join("vendor/unsearchable_link.rc");
            std::os::unix::fs::symlink("../unsearchable/../vendor/lib.rc", &pkg_unsearchable_link)
                .expect("symlink vendor/unsearchable_link.rc");
            let pkg_unsearchable_src = "edition \"2027\"\nimport \"pkg/unsearchable_link.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
            let pkg_check_caller = dir.path.join("src/pkg_unsearchable.rc");
            for mode in [0o000, 0o444] {
                std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(mode))
                    .expect("chmod unsearchable");
                let err =
                    parse_file_configured(&pkg_check_caller, pkg_unsearchable_src, &virt_opts)
                        .err()
                        .unwrap_or_else(|| {
                            panic!("pkg/unsearchable_link.rc must fail at mode {mode:o}")
                        });
                assert!(
                    err.diagnostics.iter().any(|d| d.code == Code::Import),
                    "pkg unsearchable mode {mode:o}: {:?}",
                    err.diagnostics
                );
            }
            std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(0o755))
                .expect("restore unsearchable");
        }

        let hops_dir = dir.path.join("hops");
        std::fs::create_dir_all(&hops_dir).expect("create hops dir");
        std::os::unix::fs::symlink("../vendor", hops_dir.join("d0")).expect("symlink d0");
        for i in 1..40 {
            std::os::unix::fs::symlink(format!("d{}", i - 1), hops_dir.join(format!("d{i}")))
                .expect("symlink chain");
        }
        std::os::unix::fs::symlink("d39/lib.rc", hops_dir.join("f41.rc")).expect("symlink f41");
        if std::fs::read_to_string(hops_dir.join("d39/lib.rc")).is_ok()
            && std::fs::read_to_string(hops_dir.join("f41.rc")).is_err()
        {
            let ctrl = dir.write(
                "src/eloop_ctrl.rc",
                "edition \"2027\"\nimport \"../hops/d39/lib.rc\" as C\nx: u32\nfn main() { x += C::STEP }\n",
            );
            let ctrl_src = std::fs::read_to_string(&ctrl).expect("read eloop_ctrl");
            parse_file_configured(&ctrl, &ctrl_src, &virt_opts)
                .map_err(|e| e.diagnostics)
                .expect("40-hop control must pass");

            let eloop_valid_first = dir.write(
                "src/eloop_valid_first.rc",
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"../hops/f41.rc\" as A\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            );
            let src = std::fs::read_to_string(&eloop_valid_first).expect("read eloop_valid_first");
            let err = parse_file_configured(&eloop_valid_first, &src, &virt_opts)
                .err()
                .expect("41-hop ELOOP valid-first must fail");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "41-hop valid-first: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports.read(&dir.path.join("hops/f41.rc")).is_err(),
                "ImportSnapshot::read must reject 41-hop ELOOP path"
            );

            let eloop_invalid_first = dir.write(
                "src/eloop_invalid_first.rc",
                "edition \"2027\"\nimport \"../hops/f41.rc\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() { x += B::STEP }\n",
            );
            let src =
                std::fs::read_to_string(&eloop_invalid_first).expect("read eloop_invalid_first");
            let err = parse_file_configured(&eloop_invalid_first, &src, &virt_opts)
                .err()
                .expect("41-hop ELOOP invalid-first must fail");
            let import_errs: Vec<_> = err
                .diagnostics
                .iter()
                .filter(|d| d.code == Code::Import)
                .collect();
            assert_eq!(
                import_errs.len(),
                1,
                "41-hop invalid-first must not poison valid import: {:?}",
                err.diagnostics
            );
            assert!(err.imports.by_key().contains_key(&lib_canon));
            assert!(!err.imports.read_errors().contains_key(&lib_canon));
        }
    }

    dir.write(
        "spec/lang/examples/scoped/mod.rc",
        "edition \"2027\"\nconst STEP: u32 = 3\n",
    );
    let virt_pkg_file = dir.path.canonicalize().unwrap().join("vendor/unsaved.rc");
    let has_virt = |p: &std::path::Path| p == virt_pkg_file;
    let read_virt = |p: &std::path::Path| {
        if p == virt_pkg_file {
            Ok("edition \"2027\"\nconst STEP: u32 = 5\n".to_owned())
        } else {
            std::fs::read_to_string(p)
        }
    };
    let pkg_opts = ParseFileOptions {
        read: &read_virt,
        has_virtual: Some(&has_virt),
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let pkg_caller = dir.path.join("src/pkg_caller.rc");
    let std_root = recant_syntax::stdlib_roots(&pkg_caller)
        .into_iter()
        .find(|p| p.is_dir())
        .expect("active stdlib root");
    fn find_nested_rc(
        root: &std::path::Path,
        cur: &std::path::Path,
    ) -> Option<(String, std::path::PathBuf)> {
        let mut entries: Vec<_> = std::fs::read_dir(cur)
            .ok()?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("rc") {
                let rel = p
                    .strip_prefix(root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                return Some((rel, p));
            }
            if p.is_dir()
                && let Some(found) = find_nested_rc(root, &p)
            {
                return Some(found);
            }
        }
        None
    }
    let std_file = ["mod.rc", "bits.rc"]
        .into_iter()
        .map(|name| (name.to_owned(), std_root.join(name)))
        .find(|(_, p)| p.is_file())
        .or_else(|| find_nested_rc(&std_root, &std_root))
        .expect("at least one .rc file in active stdlib root");
    let std_name = format!("std/{}", std_file.0);
    let std_bad_dot = format!("{std_name}/.");
    let std_bad_slash = format!("{std_name}/");
    let std_canon = std::fs::canonicalize(&std_file.1).expect("canonicalize active stdlib mod");
    let pkg_ok =
        "edition \"2027\"\nimport \"pkg/unsaved.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
    parse_file_configured(&pkg_caller, pkg_ok, &pkg_opts)
        .map_err(|e| e.diagnostics)
        .expect("valid virtual package import must pass");
    for (good_named, good_key, bad_named) in [
        ("pkg/unsaved.rc", &virt_pkg_file, "pkg/unsaved.rc/."),
        ("pkg/unsaved.rc", &virt_pkg_file, "pkg/unsaved.rc/"),
        ("pkg/lib.rc", &lib_canon, "pkg/lib.rc/."),
        ("pkg/lib.rc", &lib_canon, "pkg/lib.rc/"),
        (std_name.as_str(), &std_canon, std_bad_dot.as_str()),
        (std_name.as_str(), &std_canon, std_bad_slash.as_str()),
    ] {
        let valid_first = format!(
            "edition \"2027\"\nimport \"{good_named}\" as B\nimport \"{bad_named}\" as A\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        let err = parse_file_configured(&pkg_caller, &valid_first, &pkg_opts)
            .err()
            .unwrap_or_else(|| panic!("named valid-first must reject {bad_named}"));
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "named valid-first {bad_named}: {:?}",
            err.diagnostics
        );

        let invalid_first = format!(
            "edition \"2027\"\nimport \"{bad_named}\" as A\nimport \"{good_named}\" as B\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        let err = parse_file_configured(&pkg_caller, &invalid_first, &pkg_opts)
            .err()
            .unwrap_or_else(|| panic!("named invalid-first must reject {bad_named}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "named invalid-first {bad_named} must not poison {good_named}: {:?}",
            err.diagnostics
        );
        assert!(
            err.imports.by_key().contains_key(good_key),
            "named invalid-first {bad_named} must still load {good_named}"
        );
    }

    #[cfg(unix)]
    {
        use std::io::ErrorKind;
        use std::os::unix::fs::PermissionsExt;

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }

        let mdir = TempDir::new("manifest-perm-guard");
        mdir.write(
            "recant.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        let locked = mdir.path.join("locked");
        std::fs::create_dir_all(&locked).expect("locked dir");
        let _restore = RestoreMode(locked.clone());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");

        if std::fs::read_to_string(mdir.path.join("locked/../recant.toml"))
            .is_err_and(|e| e.kind() == ErrorKind::PermissionDenied)
        {
            let res = recant_syntax::manifest::Manifest::discover(&mdir.path.join("locked/.."));
            assert!(
                res.is_err(),
                "Manifest::discover bypassed mode 000 dir: {res:?}"
            );
        }

        let bad_utf8 = mdir.path.join("bad_utf8.rc");
        let caller = mdir.write(
            "caller.rc",
            "edition \"2027\"\nimport \"bad_utf8.rc\" as B\nx: u32\nfn main() { x += B::K }\n",
        );
        std::fs::write(&bad_utf8, [0xffu8, 0xfe, b'\n']).expect("write invalid utf8");
        let bad_canon = std::fs::canonicalize(&bad_utf8).expect("canonicalize bad_utf8");
        let read_fs = |p: &Path| std::fs::read_to_string(p);
        let opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: Some(None),
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        let src = std::fs::read_to_string(&caller).expect("read caller");
        let err = parse_file_configured(&caller, &src, &opts)
            .err()
            .expect("invalid utf8 import fails");
        assert!(err.imports.existing_read_errors().contains_key(&bad_canon));
        assert!(err.imports.missing_read_errors().is_empty());
        std::fs::remove_file(&bad_utf8).expect("remove bad_utf8");
        let read_err = err
            .imports
            .read(&bad_utf8)
            .expect_err("vanished bad_utf8 fails");
        assert_eq!(
            read_err.kind(),
            ErrorKind::NotFound,
            "ImportSnapshot::read reused UTF-8 error after removal: {read_err}"
        );
    }
}
