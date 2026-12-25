use recant_ast::diag::Code;
use recant_syntax::parse_checked;

#[test]
fn transitive_three_deep_global_write_inside_nested_if_is_rejected() {
    let src = "\
outer flag g
procedure leaf
  g += 1
procedure mid
  call leaf
procedure top
  call mid
procedure main
  if outer then
    if flag then
      if g == 0 then
        call top
      fi
    fi
  fi
";
    let ds = parse_checked(src).expect_err("3-deep transitive write to g refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`g` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );
    assert_eq!(&src[ds[0].span.start..ds[0].span.end], "fi");

    let nested_both = "\
flag g
procedure leaf
  g += 1
procedure mid
  call leaf
procedure top
  call mid
procedure main
  if g == 0 then
    if flag then
      if g == 1 then
        call top
      fi
    fi
  fi
";
    let ds = parse_checked(nested_both).expect_err("outer and inner omitted fi both see g write");
    assert_eq!(ds.len(), 2, "{ds:?}");
    assert!(
        ds.iter().all(|d| d.code == Code::IfConditionWrite),
        "{ds:?}"
    );
    assert!(
        ds.iter()
            .all(|d| d.message.contains("`g` is modified in the `then` branch")),
        "{ds:?}"
    );
    assert!(ds[0].span.start < ds[1].span.start, "{ds:?}");
    for d in &ds {
        assert_eq!(&nested_both[d.span.start..d.span.end], "fi");
    }
}

#[test]
fn callee_mutating_parameter_alias_is_rejected_with_exact_precision() {
    let untouched_sibling = "\
x y
procedure inc(u)
  u += 1
procedure forward(v, w)
  call inc(v)
procedure main
  if y then
    call forward(x, y)
  fi
";
    parse_checked(untouched_sibling).expect("unmodified sibling parameter allowed");

    let mutated_global_alias = "\
x y
procedure inc(u)
  u += 1
procedure forward(v, w)
  call inc(v)
procedure main
  if x then
    call forward(x, y)
  fi
";
    let ds = parse_checked(mutated_global_alias).expect_err("mutated parameter alias refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`x` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );

    let mutated_param_alias = "\
x y
procedure inc(u)
  u += 1
procedure forward(v, w)
  call inc(v)
procedure outer(p, q)
  if p then
    call forward(p, q)
  fi
procedure main
  call outer(x, y)
";
    let ds = parse_checked(mutated_param_alias).expect_err("caller param alias mutation refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`p` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );

    let recursive_param_swap = "\
x y
procedure rot(a, b)
  a += 1;
  if b then
    call rot(b, a)
  fi b
procedure main
  if y then
    call rot(x, y)
  fi
";
    let ds = parse_checked(recursive_param_swap).expect_err("recursive param swap refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`y` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );
}

#[test]
fn with_setup_omitted_fi_reuses_and_invalidates_write_table_cleanly() {
    let reused = "\
a b out
procedure main
  with
    let t = a;
    if a == 0 then
      t += b
    fi
  do
    out ^= t
  end;
  if out == 0 then
    out += 1
  fi
";
    let ds = parse_checked(reused).expect_err("reused write table catches post-with omitted fi");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`out` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );

    let pebbled_ok = "\
a b out
procedure main
  with
    let t = a;
    if t == 0 then
      t += b
    fi
  do
    out ^= t
  end
";
    parse_checked(pebbled_ok).expect("mutating omitted fi in with setup gets branch token");

    let pebbled_then_bad = "\
a b out
procedure main
  with
    let t = a;
    if t == 0 then
      t += b
    fi
  do
    out ^= t
  end;
  if out == 0 then
    out += 1
  fi
";
    let ds = parse_checked(pebbled_then_bad)
        .expect_err("invalidated write table rebuild catches post-with omitted fi");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite, "{ds:?}");
    assert!(
        ds[0]
            .message
            .contains("`out` is modified in the `then` branch"),
        "{}",
        ds[0].message
    );
}
