//! Tests for ergonomic `if` statements (#1053): optional `else` arm,
//! optional `fi` exit assertion, and `R-WF-026` (`if-condition-write`).

use recant_ast::diag::Code;
use recant_syntax::print::print;
use recant_syntax::{parse_checked, parse_file_checked};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("recant-if-exit-{tag}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn write(&self, rel: &str, contents: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&p, contents).expect("write temp file");
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn optional_else_and_optional_fi_desugar_to_exact_core_if() {
    let short = "a b\nprocedure main\n  if a == 0 then\n    b += 1\n  fi\n";
    let full = "a b\nprocedure main\n  if a == 0 then\n    b += 1\n  else\n    skip\n  fi a == 0\n";
    let p_short = parse_checked(short).expect("short form parses");
    let p_full = parse_checked(full).expect("full form parses");
    assert_eq!(p_short.unspanned(), p_full.unspanned());
    assert_eq!(p_short.vars.len(), 2, "zero extra ancilla slots");
    assert_eq!(print(&p_short), print(&p_full));
}

#[test]
fn optional_else_with_explicit_fi_and_explicit_else_with_optional_fi() {
    let opt_else = "x y\nprocedure main\n  if x == 0 then\n    x += 1;\n    y += 1\n  fi y == 1\n";
    let opt_else_full = "x y\nprocedure main\n  if x == 0 then\n    x += 1;\n    y += 1\n  else\n    skip\n  fi y == 1\n";
    assert_eq!(
        parse_checked(opt_else).expect("opt else").unspanned(),
        parse_checked(opt_else_full).expect("full").unspanned()
    );

    let opt_fi = "c x\nprocedure main\n  if c then\n    x += 1\n  else\n    x += 2\n  fi\n";
    let opt_fi_full = "c x\nprocedure main\n  if c then\n    x += 1\n  else\n    x += 2\n  fi c\n";
    assert_eq!(
        parse_checked(opt_fi).expect("opt fi").unspanned(),
        parse_checked(opt_fi_full).expect("full").unspanned()
    );
}

#[test]
fn nested_ergonomic_ifs_have_no_dangling_else_ambiguity() {
    let src = "\
a b x
procedure main
  if a then
    if b then
      x += 1
    fi
  else
    if b then
      x += 2
    fi
  fi
";
    let expected = "\
a b x
procedure main
  if a then
    if b then
      x += 1
    else
      skip
    fi b
  else
    if b then
      x += 2
    else
      skip
    fi b
  fi a
";
    assert_eq!(
        parse_checked(src).expect("nested").unspanned(),
        parse_checked(expected).expect("expected").unspanned()
    );
}

#[test]
fn constant_conditions_local_flag_and_park_wake_are_allowed() {
    let src = "\
x y
procedure main
  if 1 then x += 1 fi;
  if 0 then x += 2 fi;
  local flag = x == 1 do
    if flag then
      x += 1
    fi
  delocal flag = x == 2;
  if x == 2 then
    park x;
    y += 1;
    wake x
  fi
";
    parse_checked(src).expect("valid forms parse");
}

#[test]
fn direct_writes_in_then_else_and_nested_blocks_are_rejected() {
    let cases = [
        (
            "then update",
            "x\nprocedure main\n  if x == 0 then x += 1 fi\n",
            "`x` is modified in the `then` branch",
        ),
        (
            "else xor",
            "x y\nprocedure main\n  if x == 0 then y += 1 else x ^= 1 fi\n",
            "`x` is modified in the `else` branch",
        ),
        (
            "both branches",
            "x\nprocedure main\n  if x == 0 then x += 1 else x += 2 fi\n",
            "`x` is modified in both branches",
        ),
        (
            "multiple vars across branches",
            "a b\nprocedure main\n  if (a == 0) & (b == 0) then a += 1 else b += 1 fi\n",
            "`a`, `b` are modified in the `then` and `else` branches",
        ),
        (
            "swap",
            "x y\nprocedure main\n  if x then y <=> x fi\n",
            "`x` is modified in the `then` branch",
        ),
        (
            "memory exchange",
            "x a\nprocedure main\n  if x then x <=> m[a] fi\n",
            "`x` is modified in the `then` branch",
        ),
        (
            "array xor",
            "array arr[4]\nx\nprocedure main\n  if x then x ^= arr[0] fi\n",
            "`x` is modified in the `then` branch",
        ),
        (
            "burn",
            "x\nprocedure main\n  if x then burn x fi\n",
            "`x` is modified in the `then` branch",
        ),
        (
            "nested for loop write",
            "x\nprocedure main\n  if x == 0 then\n    for i = 0 to 2 do\n      x += 1\n    rof\n  fi\n",
            "`x` is modified in the `then` branch",
        ),
    ];
    for (tag, src, want) in cases {
        let ds = parse_checked(src).expect_err(tag);
        assert_eq!(ds.len(), 1, "{tag}: {ds:?}");
        assert_eq!(ds[0].code, Code::IfConditionWrite, "{tag}: {ds:?}");
        assert!(
            ds[0].message.contains(want),
            "{tag}: expected `{want}` in `{}`",
            ds[0].message
        );
        assert_eq!(&src[ds[0].span.start..ds[0].span.end], "fi", "{tag}");
    }
}

#[test]
fn array_element_update_does_not_falsely_flag_index() {
    let src = "\
array a[4]
i
procedure main
  if i == 0 then
    a[i] += 1
  fi
";
    parse_checked(src).expect("a[i] += 1 does not modify i");
}

#[test]
fn zero_arg_and_recursive_calls_propagate_writes() {
    let direct = "\
x
procedure bump
  x += 1
procedure main
  if x == 0 then call bump fi
";
    let ds = parse_checked(direct).expect_err("call bump writes x");
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].code, Code::IfConditionWrite);

    let uncall = "\
x
procedure bump
  x += 1
procedure main
  if x == 0 then uncall bump fi
";
    let ds = parse_checked(uncall).expect_err("uncall bump writes x");
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].code, Code::IfConditionWrite);

    let recursive = "\
n x
procedure down
  if n == 0 then
    x += 1
  else
    n -= 1;
    call down
  fi x == 1
procedure main
  if n == 2 then call down fi
";
    let ds = parse_checked(recursive).expect_err("recursive call writes n");
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(ds[0].message.contains("`n`"));
}

#[test]
fn parameterized_calls_and_struct_fields_have_exact_precision() {
    let ok = "\
struct Pair { a, b }
struct Pair p
flag out

procedure inc(x)
  x += 1

procedure bump_b(struct Pair s)
  call inc(s.b)

procedure wrap(struct Pair r)
  if r.a then
    call bump_b(r)
  fi

procedure main
  if flag then
    call inc(out)
  fi;
  if p.a then
    call bump_b(p)
  fi;
  call wrap(p)
";
    parse_checked(ok).expect("disjoint scalar and struct field writes allowed");

    let bad_global_field = "\
struct Pair { a, b }
struct Pair p

procedure inc(x)
  x += 1

procedure bump_a(struct Pair s)
  call inc(s.a)

procedure main
  if p.a then
    call bump_a(p)
  fi
";
    let ds = parse_checked(bad_global_field).expect_err("bump_a writes p.a");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(
        ds[0].message.contains("`p.a`"),
        "expected surface field name `p.a`, got: {}",
        ds[0].message
    );

    let bad_param_field = "\
struct Pair { a, b }
struct Pair p

procedure bump_a(struct Pair s)
  s.a += 1

procedure check_r(struct Pair r)
  if r.a then
    call bump_a(r)
  fi

procedure main
  call check_r(p)
";
    let ds = parse_checked(bad_param_field).expect_err("bump_a writes r.a");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(ds[0].message.contains("`r.a`"), "{}", ds[0].message);

    let bad_uncalled_template = "\
x
procedure dead(a)
  if a == 0 then
    a += 1
  fi
procedure main
  x += 1
";
    let ds = parse_checked(bad_uncalled_template).expect_err("uncalled template checked");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
}

#[test]
fn imported_procedures_check_omitted_fi_with_file_and_line() {
    let dir = TempDir::new("imports");
    dir.write(
        "ok_lib.rc",
        "procedure inc(x)\n  x += 1\nprocedure cond_inc(flag, out)\n  if flag then\n    call inc(out)\n  fi\n",
    );
    let ok_main = dir.write(
        "ok_main.rc",
        "import \"ok_lib.rc\"\nf v\nprocedure main\n  call cond_inc(f, v)\n",
    );
    let ok_src = fs::read_to_string(&ok_main).unwrap();
    parse_file_checked(&ok_main, &ok_src).expect("valid imported omitted fi");

    dir.write(
        "bad_lib.rc",
        "procedure bad(x)\n  if x == 0 then\n    x += 1\n  fi\n",
    );
    let bad_main = dir.write(
        "bad_main.rc",
        "import \"bad_lib.rc\"\nx\nprocedure main\n  call bad(x)\n",
    );
    let bad_src = fs::read_to_string(&bad_main).unwrap();
    let ds = parse_file_checked(&bad_main, &bad_src).expect_err("bad imported omitted fi");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(
        ds[0]
            .message
            .contains("in imported file `bad_lib.rc` (4:3):"),
        "expected imported file and line:col, got: {}",
        ds[0].message
    );

    let root_calls_imported = dir.write(
        "root_bad.rc",
        "import \"ok_lib.rc\"\nx\nprocedure main\n  if x == 0 then\n    call inc(x)\n  fi\n",
    );
    let root_src = fs::read_to_string(&root_calls_imported).unwrap();
    let ds = parse_file_checked(&root_calls_imported, &root_src)
        .expect_err("root calling imported mutator");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(ds[0].message.contains("`x`"), "{}", ds[0].message);
}

#[test]
fn undeclared_condition_in_omitted_fi_reports_once() {
    let src = "x\nprocedure main\n  if bogus then x += 1 fi\n";
    let ds = parse_checked(src).expect_err("bogus is undeclared");
    assert_eq!(
        ds.len(),
        1,
        "omitted fi must not duplicate undeclared error: {ds:?}"
    );
    assert_eq!(ds[0].code, Code::Undeclared);
}

#[test]
fn callee_private_local_does_not_falsely_trigger_omitted_fi() {
    let src = "\
x
procedure helper
  local flag = 0 do
    flag += 1;
    flag -= 1
  delocal flag = 0
procedure test(flag)
  if flag then
    call helper
  fi
procedure main
  if x then
    call test(x)
  fi
";
    parse_checked(src).expect("callee private local named `flag` must not taint caller param");
}

#[test]
fn recursive_write_to_own_local_slot_still_triggers_omitted_fi() {
    let direct = "\
n
procedure recur
  local flag = 0 do
    flag += 1;
    flag -= 1;
    if !flag then
      if n then n -= 1; call recur; n += 1 fi n
    fi
  delocal flag = 0
procedure main
  call recur
";
    let ds = parse_checked(direct).expect_err("recursive write to own local slot refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);

    let mutual = "\
n
procedure mid
  call recur
procedure recur
  local flag = 0 do
    flag += 1;
    flag -= 1;
    if !flag then
      if n then n -= 1; call mid; n += 1 fi n
    fi
  delocal flag = 0
procedure main
  call recur
";
    let ds = parse_checked(mutual).expect_err("mutual recursive write to local slot refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);

    let dir = std::env::temp_dir().join(format!("recant-if-exit-rec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(
        dir.join("lib.rc"),
        "\
procedure recur
  local flag = 0 do
    flag += 1;
    flag -= 1;
    if !flag then
      call recur
    fi
  delocal flag = 0
",
    )
    .expect("lib.rc");
    let root = dir.join("root.rc");
    let root_src = "import \"lib.rc\"\nprocedure main\n  call recur\n";
    std::fs::write(&root, root_src).expect("root.rc");
    let ds = parse_file_checked(&root, root_src).expect_err("imported recursive local refused");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
}

#[path = "if_exit_hotpaths.rs"]
mod hotpaths;
