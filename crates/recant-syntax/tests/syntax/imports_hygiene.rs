//! Import isolation, duplicate export, contract anchoring, and private slot leak diagnostics.

use crate::check_harness::{TempDir, parse_temp};
use recant_ast::diag::Code;
use recant_syntax::parse_file_checked;
use recant_syntax::render::human_all;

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
