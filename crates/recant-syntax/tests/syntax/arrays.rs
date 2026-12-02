//! Named fixed-length reversible arrays (`array a[N]`), bounds-checked
//! indexed operations (`x <=> a[e]`, `x ^= a[e]`, `a[e] op= rhs`), and L2
//! disjoint array-parameter aliasing (spec/lang/README.md, Derived forms).

use crate::cases;

use cases::{At, example, expect, want};
use recant_syntax::diag::Code;
use recant_syntax::lower::lower;
use recant_syntax::{parse, parse_checked};

fn same(sugar: &str, core: &str) {
    let a = parse(sugar).unwrap_or_else(|d| panic!("{sugar}\n{d:?}"));
    let b = parse(core).unwrap_or_else(|d| panic!("{core}\n{d:?}"));
    assert_eq!(a.unspanned(), b.unspanned(), "{sugar}");
    let (a, b) = (lower(&a).expect("checks"), lower(&b).expect("checks"));
    assert_eq!(a, b, "{sugar}");
}

fn codes_of(src: &str) -> Vec<Code> {
    parse_checked(src)
        .expect_err("expected diagnostics")
        .into_iter()
        .map(|d| d.code)
        .collect()
}

fn rejects(
    name: &str,
    from: &str,
    to: &str,
    code: Code,
    at: At,
    text: &'static str,
    says: &'static str,
) {
    expect(name, &[(from, to)], &[want(code, at, text, says)]);
}

#[test]
fn array_ops_lower_to_symmetric_bounds_checked_core_memory() {
    let b0 = "if 1 then skip else skip fi i < 4";
    let b1 = "if 1 then skip else skip fi i < 3";
    let z = "if 1 then skip else skip fi _arr == 0";
    same(
        "x i k\narray a[4]\narray b[3]\nprocedure main\n  x <=> a[i];\n  x ^= b[i];\n  b[i] += k",
        &format!(
            "x i k _arr\nprocedure main\n  \
             {b0}; x <=> m[i]; {b0};\n  \
             {b1}; x ^= m[4 + i]; {b1};\n  \
             {b1}; {z}; _arr <=> m[4 + i]; _arr += k; _arr <=> m[4 + i]; {z}; {b1}"
        ),
    );
    // all five update operators lower cleanly with distinct temp slots
    let all_ops = "k\narray a[4]\nprocedure main\n  \
                   a[0] += k; a[1] -= k; a[2] ^= k; a[3] rotl= 5; a[3] rotr= 5";
    let p = parse_checked(all_ops).expect("all five array update ops valid");
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["k", "_arr", "_arr_1", "_arr_2", "_arr_3", "_arr_4"]);

    // static in-bounds literal indices omit tautological bounds assertions and fold base + k;
    // out-of-bounds literal indices keep both bounds assertions so SAssert still fires
    let oob = "if 1 then skip else skip fi 3 < 3";
    same(
        "x k\narray a[4]\narray b[3]\nprocedure main\n  x <=> a[0];\n  x ^= b[2];\n  b[1] += k;\n  x ^= b[3]",
        &format!(
            "x k _arr\nprocedure main\n  \
             x <=> m[0];\n  \
             x ^= m[6];\n  \
             {z}; _arr <=> m[5]; _arr += k; _arr <=> m[5]; {z};\n  \
             {oob}; x ^= m[7]; {oob}"
        ),
    );
}

#[test]
fn array_param_specialization_binds_bases_and_reuses_for_uncall() {
    let p = parse_checked(&example("scoped/array_mix_proc.rc")).expect("valid");
    let proc_names: Vec<&str> = p.procs.iter().map(|q| q.name.text.as_str()).collect();
    assert_eq!(proc_names, ["mix__a_b_k", "mix__b_a_k", "main"]);
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["k", "idx", "tag", "i", "t", "_arr", "_arr_1"]);
    // mix__a_b_k reads src=b at m[4 + i] and updates dst=a at m[i];
    // mix__b_a_k reads src=a at m[i] and updates dst=b at m[4 + i]
    let printed = recant_syntax::print::print(&p);
    let first = printed
        .split("procedure mix__b_a_k")
        .next()
        .expect("mix__a_b_k section");
    let second = printed
        .split("procedure mix__b_a_k")
        .nth(1)
        .expect("mix__b_a_k section");
    assert!(first.contains("t <=> m[4 + i]"), "{first}");
    assert!(first.contains("_arr <=> m[i]"), "{first}");
    assert!(second.contains("t <=> m[i]"), "{second}");
    assert!(second.contains("_arr <=> m[4 + i]"), "{second}");
}

#[test]
fn array_size_zero_overflow_and_length_mismatch_are_refused() {
    rejects(
        "scoped/fir_array.rc",
        "array x[4]",
        "array x[0]",
        Code::ArraySize,
        At::Edit(0, 0, 9),
        "0",
        "length at least 1",
    );
    expect(
        "scoped/array_mix_proc.rc",
        &[("array a[4]", "array a[8]")],
        &[
            want(
                Code::ArraySize,
                At::Edit(0, 23, 12),
                "a",
                "has length 8, expected `array[4]` for parameter `dst` of `mix`",
            ),
            want(
                Code::ArraySize,
                At::Edit(0, 25, 14),
                "a",
                "has length 8, expected `array[4]` for parameter `dst` of `mix`",
            ),
            want(
                Code::ArraySize,
                At::Edit(0, 26, 15),
                "a",
                "has length 8, expected `array[4]` for parameter `src` of `mix`",
            ),
        ],
    );
    let zero_param = "array a[4]\nprocedure p(array u[0])\n  skip\nprocedure main\n  call p(a)";
    assert_eq!(codes_of(zero_param), [Code::ArraySize]);

    let overflow = "x\narray a[0xFFFFFFFF]\narray b[1]\nprocedure main\n  x ^= a[0]";
    let ds = parse_checked(overflow).expect_err("overflow refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::ArraySize);
    assert!(ds[0].message.contains("2^32 - 1"), "{ds:?}");
}

#[test]
fn mixing_raw_memory_with_declared_arrays_is_refused() {
    rejects(
        "scoped/fir_array.rc",
        "out ^= x[tap]",
        "out ^= m[tap]",
        Code::RawMemoryMix,
        At::Edit(0, 0, 10),
        "m[tap]",
        "cannot be mixed with declared `array`s",
    );
    let param_only = "x\nprocedure p(array u[4])\n  x ^= u[0]\nprocedure main\n  x <=> m[0]";
    assert_eq!(codes_of(param_only), [Code::RawMemoryMix]);
}

#[test]
fn array_kind_mismatches_are_refused_without_cascades() {
    rejects(
        "scoped/fir_array.rc",
        "out ^= x[tap]",
        "out ^= y[tap]",
        Code::ArrayKind,
        At::Edit(0, 0, 10),
        "y",
        "`y` is a scalar variable, not an array",
    );
    rejects(
        "scoped/array_mix_proc.rc",
        "call mix(a, b, k);",
        "call mix(tag, b, k);",
        Code::ArrayKind,
        At::Edit(0, 0, 12),
        "tag",
        "scalar variable, expected `array[4]`",
    );
    let scalar_positions = [
        "y\narray a[4]\nprocedure main\n  y += a",
        "y\narray a[4]\nprocedure main\n  a += 1",
        "y\narray a[4]\nprocedure main\n  y <=> a",
        "y\narray a[4]\nprocedure main\n  park a",
        "y\narray a[4]\nprocedure main\n  burn a",
        "y\narray a[4]\nprocedure p(v)\n  v += 1\nprocedure main\n  call p(a)",
        "y\narray a[4]\nprocedure p(array u[4])\n  u += 1\nprocedure main\n  y += 1",
        "y\narray a[4]\nprocedure p(array u[4])\n  y ^= u[0]\nprocedure main\n  for i = 0 to 3 do call p(i) rof",
    ];
    for src in scalar_positions {
        assert_eq!(codes_of(src), [Code::ArrayKind], "{src}");
    }
}

#[test]
fn array_duplicates_shadows_self_update_index_write_and_undeclared() {
    let dup_arr = "y\narray a[4]\narray a[2]\nprocedure main\n  y ^= a[0]";
    assert_eq!(codes_of(dup_arr), [Code::Duplicate]);

    let scalar_then_arr = "a\narray a[4]\nprocedure main\n  a += 1";
    assert_eq!(codes_of(scalar_then_arr), [Code::Duplicate]);

    let arr_then_scalar = "array a[4]\na\nprocedure main\n  a[0] += 1";
    assert_eq!(codes_of(arr_then_scalar), [Code::Duplicate]);

    let shadow_local = "y\narray a[4]\nprocedure main\n  local a = 0 do y += a delocal a = 0";
    assert_eq!(codes_of(shadow_local), [Code::Shadow]);

    let shadow_param =
        "y\narray a[4]\nprocedure p(array a[4])\n  y ^= a[0]\nprocedure main\n  y += 1";
    assert_eq!(codes_of(shadow_param), [Code::Shadow]);

    let shadow_arr_param = "y\narray a[4]\nprocedure p(array u[4])\n  local u = 0 do y += u delocal u = 0\nprocedure main\n  call p(a)";
    assert_eq!(codes_of(shadow_arr_param), [Code::Shadow]);

    // R-WF-004 reported once, not duplicated by bounds lowering
    let self_exch = "x\narray a[4]\nprocedure main\n  x <=> a[x]";
    assert_eq!(codes_of(self_exch), [Code::SelfUpdate]);
    let self_xor = "x\narray a[4]\nprocedure main\n  x ^= a[x + 1]";
    assert_eq!(codes_of(self_xor), [Code::SelfUpdate]);

    // R-WF-009 on writing a for-loop index with an array load/exchange (direct & transitive)
    let idx_write = "array a[4]\nprocedure main\n  for i = 0 to 3 do i ^= a[0] rof";
    assert_eq!(codes_of(idx_write), [Code::IndexWrite]);
    let idx_write_proc = "array a[4]\n\
                          procedure load(v, array u[4])\n  v <=> u[0]\n\
                          procedure main\n  for i = 0 to 3 do call load(i, a) rof";
    assert_eq!(codes_of(idx_write_proc), [Code::IndexWrite]);
    // read-only index param used in array indexing is allowed
    let idx_read_proc = "array a[4]\n\
                         procedure bump(k, array u[4])\n  u[k] += 1\n\
                         procedure main\n  for i = 0 to 3 do call bump(i, a) rof";
    parse_checked(idx_read_proc).expect("read-only for index in array param proc allowed");

    // R-WF-003 reported once per missing name (never cloned across bounds asserts)
    let missing_arr = "x\nprocedure main\n  x ^= ghost[0]";
    assert_eq!(codes_of(missing_arr), [Code::Undeclared]);
    let missing_idx = "x\narray a[4]\nprocedure main\n  x ^= a[ghost]";
    assert_eq!(codes_of(missing_idx), [Code::Undeclared]);
    let missing_upd = "array a[4]\nprocedure main\n  a[ghost1] += ghost2";
    assert_eq!(codes_of(missing_upd), [Code::Undeclared, Code::Undeclared]);
}

#[test]
fn l2_array_parameter_aliasing_and_recursion_are_refused() {
    rejects(
        "scoped/array_mix_proc.rc",
        "call mix(a, b, k);",
        "call mix(a, a, k);",
        Code::AliasedArgument,
        At::Edit(0, 0, 15),
        "a",
        "passed more than once to `mix`",
    );
    rejects(
        "scoped/array_mix_proc.rc",
        "uncall mix(a, b, k);",
        "uncall mix(a, a, k);",
        Code::AliasedArgument,
        At::Edit(0, 0, 17),
        "a",
        "passed more than once to `mix`",
    );
    // direct global array aliasing
    let direct = "y\narray a[4]\n\
                  procedure p(array u[4])\n  y ^= a[0]; y ^= u[0]\n\
                  procedure main\n  call p(a)";
    let ds = parse_checked(direct).expect_err("direct global array alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0].message.contains("aliases declared array `a`"),
        "{ds:?}"
    );

    // transitive global array aliasing through a 0-arg helper
    let via_zero = "y\narray a[4]\n\
                    procedure touch\n  y ^= a[0]\n\
                    procedure p(array u[4])\n  call touch; y ^= u[0]\n\
                    procedure main\n  call p(a)";
    assert_eq!(codes_of(via_zero), [Code::AliasedArgument]);

    // transitive global array aliasing through a nested parameterized helper
    let via_nested = "y\narray a[4]\n\
                      procedure inner(array w[4])\n  y ^= a[0]; y ^= w[0]\n\
                      procedure outer(array u[4])\n  call inner(u)\n\
                      procedure main\n  call outer(a)";
    assert_eq!(codes_of(via_nested), [Code::AliasedArgument]);

    // callee passes global array `a` as an argument to another helper
    let via_arg = "y\narray a[4]\n\
                   procedure inner(array w[4], array z[4])\n  y ^= w[0]; y ^= z[0]\n\
                   procedure outer(array u[4])\n  call inner(u, a)\n\
                   procedure main\n  call outer(a)";
    assert_eq!(codes_of(via_arg), [Code::AliasedArgument]);

    // forwarding the same array parameter twice
    let dup_fwd = "y\narray a[4]\n\
                   procedure inner(array w[4], array z[4])\n  y ^= w[0]; y ^= z[0]\n\
                   procedure outer(array u[4])\n  call inner(u, u)\n\
                   procedure main\n  call outer(a)";
    assert_eq!(codes_of(dup_fwd), [Code::AliasedArgument]);

    // array-parameter recursion and main array parameters
    let rec = "y\narray a[4]\n\
               procedure p(array u[4])\n  call p(u)\n\
               procedure main\n  call p(a)";
    assert_eq!(codes_of(rec), [Code::ParamRecursion]);

    let main_arr = "procedure main(array u[4])\n  skip";
    assert_eq!(codes_of(main_arr), [Code::WrongArity]);
}
