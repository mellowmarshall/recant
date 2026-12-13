//! Compile-time `const` words, named scalar-field `struct` records, `s.f`
//! places, `struct` procedure parameters, and L2 strict disjoint struct/field
//! aliasing (spec/lang/README.md, Derived forms).

use crate::cases;

use cases::{At, example, expect, want};
use recant_ast::diag::Code;
use recant_ast::lower::lower;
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
fn const_inlines_in_expressions_shifts_for_bounds_array_sizes_and_const_aliases() {
    same(
        "const N = 4\n\
         const M = N\n\
         const SHIFT = 3\n\
         const LO = 0\n\
         const HI = 3\n\
         const MASK = 0xFF\n\
         x y\n\
         array a[M]\n\
         procedure main\n\
           for i = LO to HI do\n\
             x ^= a[i];\n\
             y += (x >> SHIFT) & MASK;\n\
             x ^= a[i]\n\
           rof",
        "x y\n\
         array a[4]\n\
         procedure main\n\
           for i = 0 to 3 do\n\
             x ^= a[i];\n\
             y += (x >> 3) & 0xFF;\n\
             x ^= a[i]\n\
           rof",
    );
    // const also works in array parameter lengths
    let with_param = "const LEN = 4\n\
                      x\n\
                      array a[LEN]\n\
                      procedure load(dst, array src[LEN])\n  dst ^= src[0]\n\
                      procedure main\n  call load(x, a)";
    parse_checked(with_param).expect("const in array param length");
}

#[test]
fn struct_expands_fields_in_order_and_supports_all_place_forms() {
    same(
        "struct Pair { a, b }\n\
         x\n\
         struct Pair p\n\
         y\n\
         procedure main\n\
           p.a += x;\n\
           p.b -= 1;\n\
           p.a ^= p.b;\n\
           p.a rotl= 5;\n\
           p.b rotr= 3;\n\
           x <=> p.a;\n\
           p.a <=> p.b;\n\
           p.b <=> m[y];\n\
           p.a ^= m[y];\n\
           park p.a;\n\
           wake p.a;\n\
           parkz p.b;\n\
           wakez p.b;\n\
           burn p.b",
        "x p__a p__b y\n\
         procedure main\n\
           p__a += x;\n\
           p__b -= 1;\n\
           p__a ^= p__b;\n\
           p__a rotl= 5;\n\
           p__b rotr= 3;\n\
           x <=> p__a;\n\
           p__a <=> p__b;\n\
           p__b <=> m[y];\n\
           p__a ^= m[y];\n\
           park p__a;\n\
           wake p__a;\n\
           parkz p__b;\n\
           wakez p__b;\n\
           burn p__b",
    );
}

#[test]
fn struct_field_slot_avoids_user_scalar_name_collision_and_hides_lowered_name() {
    // explicit scalar `p__a` alongside `struct Pair p` suffixes `p.a` to `p__a_1`
    let p = parse_checked(
        "struct Pair { a, b }\n\
         struct Pair p\n\
         p__a\n\
         procedure main\n\
           p.a += 1;\n\
           p__a += 2",
    )
    .expect("disjoint core store vars");
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["p__a_1", "p__b", "p__a"]);

    // without declaring scalar `p__a`, writing `p__a` directly is Undeclared
    let raw_access = "struct Pair { a, b }\n\
                      struct Pair p\n\
                      procedure main\n\
                        p__a += 1";
    let ds = parse_checked(raw_access).expect_err("raw lowered field refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Undeclared);
    assert!(ds[0].message.contains("access it via `p.a`"), "{ds:?}");

    // parameter named `p__a` does not collide with or capture top-level `p.a`
    same(
        "struct Pair { a, b }\n\
         struct Pair p\n\
         x\n\
         procedure f(p__a)\n  p.a += p__a\n\
         procedure main\n  call f(x)",
        "p__a_1 p__b x\n\
         procedure f__x\n  p__a_1 += x\n\
         procedure main\n  call f__x",
    );
}

#[test]
fn struct_field_slot_reserves_declared_array_and_array_param_names() {
    // top-level `array s__f[1]` after `struct T s`: `s.f` gets `s__f_1`,
    // so passing `(s.f, s__f)` to `(scalar, array)` has disjoint footprints;
    // static literal `a[0]` omits the tautological `0 < 1` bounds guards
    same(
        "struct T { f }\n\
         struct T s\n\
         array s__f[1]\n\
         procedure load(v, array a[1])\n  v ^= a[0]\n\
         procedure main\n  call load(s.f, s__f)",
        "s__f_1\n\
         procedure load__s__f_1_s__f\n  s__f_1 ^= m[0]\n\
         procedure main\n  call load__s__f_1_s__f",
    );
    // reversed declaration order (`array s__f[1]` before `struct T s`)
    let rev = parse_checked(
        "struct T { f }\n\
         array s__f[1]\n\
         struct T s\n\
         procedure load(v, array a[1])\n  v ^= a[0]\n\
         procedure main\n  call load(s.f, s__f)",
    )
    .expect("disjoint field and array regardless of declaration order");
    let vars: Vec<&str> = rev.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(vars, ["s__f_1"]);

    // callee touching global array `s__f` does not alias passed `s.f`, and vice versa
    parse_checked(
        "struct T { f }\n\
         struct T s\n\
         array s__f[1]\n\
         procedure read_arr(v)\n  v ^= s__f[0]\n\
         procedure read_field(array a[1])\n  s.f ^= a[0]\n\
         procedure main\n  call read_arr(s.f); call read_field(s__f)",
    )
    .expect("global array and struct field remain disjoint in callgraph");

    // array parameter named `s__f` does not collide with or capture global `s.f`
    same(
        "struct T { f }\n\
         struct T s\n\
         array a[1]\n\
         procedure load(array s__f[1])\n  s.f ^= s__f[0]\n\
         procedure main\n  call load(a)",
        "s__f_1\n\
         procedure load__a\n  s__f_1 ^= m[0]\n\
         procedure main\n  call load__a",
    );
}

#[test]
fn struct_params_specialize_forward_and_reuse_for_uncall() {
    let p = parse_checked(&example("scoped/siphash_round.rc")).expect("valid");
    let procs: Vec<&str> = p.procs.iter().map(|q| q.name.text.as_str()).collect();
    assert_eq!(
        procs,
        [
            "arx_add__st__v0_st__v1",
            "arx_add__st__v2_st__v3",
            "arx_add__st__v0_st__v3",
            "arx_add__st__v2_st__v1",
            "sip_round__st",
            "main",
        ]
    );
    let vars: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(
        vars,
        [
            "st__v0", "st__v1", "st__v2", "st__v3", "k0", "k1", "msg", "out", "r", "r_1"
        ]
    );

    // forwarding a struct parameter to another struct-taking helper
    same(
        "struct Pair { a, b }\n\
         struct Pair p\n\
         procedure inner(struct Pair u)\n  u.a += u.b\n\
         procedure outer(struct Pair s)\n  call inner(s); s.a <=> s.b\n\
         procedure main\n  call outer(p); uncall outer(p)",
        "p__a p__b\n\
         procedure inner__p\n  p__a += p__b\n\
         procedure outer__p\n  call inner__p; p__a <=> p__b\n\
         procedure main\n  call outer__p; uncall outer__p",
    );
}

#[test]
fn const_errors_duplicates_collisions_and_shadowing_are_refused() {
    rejects(
        "scoped/crc32_byte.rc",
        "const LAST_BIT = 7",
        "const LAST_BIT = missing",
        Code::InvalidConst,
        At::Edit(0, 0, 18),
        "missing",
        "`missing` is not a declared const",
    );
    rejects(
        "scoped/pid_struct.rc",
        "const SHIFT = 16",
        "const SHIFT = sp / 2",
        Code::InvalidConst,
        At::Edit(0, 0, 15),
        "sp",
        "`sp` is not a declared const",
    );
    let bad_consts = [
        // self-referencing const
        "const A = A\nx\nprocedure main\n  x += 1",
        // non-const in array size
        "x\narray a[x]\nprocedure main\n  x ^= a[0]",
        // non-const in array parameter size
        "x\narray a[4]\nprocedure p(array u[x])\n  x ^= u[0]\nprocedure main\n  call p(a)",
        // non-const in for bound
        "x\nprocedure main\n  for i = 0 to x do skip rof",
        // writing to a const
        "const K = 5\nx\nprocedure main\n  K += 1",
        // swapping with a const
        "const K = 5\nx\nprocedure main\n  x <=> K",
        // parking or burning a const
        "const K = 5\nprocedure main\n  park K",
        "const K = 5\nprocedure main\n  burn K",
        // passing const as procedure argument
        "const K = 5\nprocedure inc(v)\n  v += 1\nprocedure main\n  call inc(K)",
    ];
    for src in bad_consts {
        assert_eq!(codes_of(src), [Code::InvalidConst], "{src}");
    }

    let dup_consts = [
        "const K = 1\nconst K = 2\nx\nprocedure main\n  x += K",
        "x\nconst x = 1\nprocedure main\n  x += 1",
        "const x = 1\nx\nprocedure main\n  skip",
        "const a = 4\narray a[4]\nprocedure main\n  skip",
        "const T = 4\nstruct T { f }\nprocedure main\n  skip",
        "struct T { f }\nconst T = 4\nprocedure main\n  skip",
        "const foo = 1\nx\nprocedure foo\n  x += foo\nprocedure main\n  call foo",
        "const main = 1\nprocedure main\n  skip",
    ];
    for src in dup_consts {
        assert_eq!(codes_of(src), [Code::Duplicate], "{src}");
    }

    let shadow_consts = [
        "const K = 4\nx\nprocedure main\n  local K = 0 do x += K delocal K = 0",
        "const K = 4\nprocedure main\n  for K = 0 to 1 do skip rof",
        "const K = 4\nx\nprocedure p(K)\n  K += 1\nprocedure main\n  call p(x)",
    ];
    for src in shadow_consts {
        assert_eq!(codes_of(src), [Code::Shadow], "{src}");
    }

    // zero-length array via const gives ArraySize
    let zero_const_arr = "const Z = 0\narray a[Z]\nprocedure main\n  skip";
    assert_eq!(codes_of(zero_const_arr), [Code::ArraySize]);
}

#[test]
fn struct_type_field_kind_and_self_errors_are_refused_without_cascades() {
    rejects(
        "scoped/crc32_byte.rc",
        "struct Crc32 ctx",
        "struct Missing ctx",
        Code::UnknownStruct,
        At::Edit(0, 0, 8),
        "Missing",
        "unknown struct type `Missing`",
    );
    rejects(
        "scoped/crc32_byte.rc",
        "st.count += 1",
        "st.nope += 1",
        Code::UnknownField,
        At::Edit(0, 0, 6),
        "nope",
        "struct `Crc32` has no field `nope`",
    );
    rejects(
        "scoped/siphash_round.rc",
        "out ^= st.v1 ^ st.v3;",
        "out ^= st ^ st.v3;",
        Code::StructKind,
        At::Edit(0, 0, 10),
        "st",
        "`st` is a struct of type `SipState` and cannot be used as a scalar variable",
    );
    rejects(
        "scoped/siphash_round.rc",
        "out ^= st.v1 ^ st.v3;",
        "out ^= k0.v1 ^ st.v3;",
        Code::StructKind,
        At::Edit(0, 0, 10),
        "k0",
        "`k0` is a scalar variable, not a struct",
    );

    let unknown_struct_param =
        "x\nprocedure p(struct Nope s)\n  s.a += 1\nprocedure main\n  x += 1";
    assert_eq!(codes_of(unknown_struct_param), [Code::UnknownStruct]);

    let unknown_field_top = "struct Pair { a, b }\nstruct Pair p\nprocedure main\n  p.z += 1";
    assert_eq!(codes_of(unknown_field_top), [Code::UnknownField]);

    let struct_kind_cases = [
        // struct used as scalar in statement / expression / park / burn
        "struct Pair { a, b }\nstruct Pair p\nprocedure main\n  p += 1",
        "struct Pair { a, b }\nstruct Pair p\nprocedure main\n  park p",
        "struct Pair { a, b }\nstruct Pair p\nprocedure main\n  burn p",
        // non-struct accessed with .f
        "const K = 1\nx\nprocedure main\n  x += K.a",
        "x\narray a[4]\nprocedure main\n  x += a.len",
        "struct Pair { a, b }\nx\nprocedure main\n  x += Pair.a",
        // mismatched struct parameter kinds and types
        "struct A { x }\nstruct B { x }\nstruct B b\nprocedure p(struct A s)\n  s.x += 1\nprocedure main\n  call p(b)",
        "struct A { x }\nv\nprocedure p(struct A s)\n  s.x += 1\nprocedure main\n  call p(v)",
        "struct A { x }\nstruct A a\nprocedure p(v)\n  v += 1\nprocedure main\n  call p(a)",
        "struct A { x }\nstruct A a\nprocedure p(struct A s)\n  s.x += 1\nprocedure main\n  call p(a.x)",
        "struct A { x }\narray u[4]\nprocedure p(struct A s)\n  s.x += 1\nprocedure main\n  call p(u)",
    ];
    for src in struct_kind_cases {
        assert_eq!(codes_of(src), [Code::StructKind], "{src}");
    }

    // struct passed where array expected or indexed with [0] -> ArrayKind
    let array_kind_cases = [
        "struct A { x }\nstruct A a\nv\nprocedure main\n  v ^= a[0]",
        "struct A { x }\nstruct A a\nprocedure p(array u[4])\n  u[0] += 1\nprocedure main\n  call p(a)",
        "const K = 4\nv\nprocedure main\n  v ^= K[0]",
    ];
    for src in array_kind_cases {
        assert_eq!(codes_of(src), [Code::ArrayKind], "{src}");
    }

    // duplicate struct types, duplicate fields, and struct shadows
    let dups = [
        "struct A { x }\nstruct A { y }\nprocedure main\n  skip",
        "struct A { x, x }\nprocedure main\n  skip",
        "struct A { x }\nstruct A p\nstruct A p\nprocedure main\n  skip",
        "struct A { x }\nprocedure A\n  skip\nprocedure main\n  call A",
    ];
    for src in dups {
        assert_eq!(codes_of(src), [Code::Duplicate], "{src}");
    }

    let shadows = [
        "struct A { x }\nstruct A p\nprocedure main\n  local p = 0 do skip delocal p = 0",
        "struct A { x }\nstruct A p\nprocedure f(struct A p)\n  p.x += 1\nprocedure main\n  skip",
        "struct A { x }\nstruct A p\nprocedure f(struct A s)\n  local s = 0 do skip delocal s = 0\nprocedure main\n  call f(p)",
    ];
    for src in shadows {
        assert_eq!(codes_of(src), [Code::Shadow], "{src}");
    }

    // scalar local shadowing a global struct must not resolve `.x` to the global struct
    let local_shadow_field =
        "struct A { x }\nstruct A p\nprocedure main\n  local p = 0 do p.x += 1 delocal p = 0";
    assert_eq!(
        codes_of(local_shadow_field),
        [Code::Shadow, Code::StructKind]
    );

    // R-WF-004 / R-WF-005 on struct fields (top-level and parameterized)
    assert_eq!(
        codes_of("struct P { a, b }\nstruct P p\nprocedure main\n  p.a += p.a"),
        [Code::SelfUpdate]
    );
    assert_eq!(
        codes_of("struct P { a, b }\nstruct P p\nprocedure main\n  p.a <=> p.a"),
        [Code::SelfSwap]
    );
    assert_eq!(
        codes_of(
            "struct P { a, b }\nprocedure f(struct P s)\n  s.a += s.a\nprocedure main\n  skip"
        ),
        [Code::SelfUpdate]
    );
    assert_eq!(
        codes_of(
            "struct P { a, b }\nprocedure f(struct P s)\n  s.a <=> s.a\nprocedure main\n  skip"
        ),
        [Code::SelfSwap]
    );
}

#[test]
fn l2_disjoint_struct_and_field_aliasing_is_enforced() {
    // 1. Passing the same struct twice
    let dup_struct = "struct Pair { a, b }\nstruct Pair p\n\
                      procedure two(struct Pair x, struct Pair y)\n  x.a += y.b\n\
                      procedure main\n  call two(p, p)";
    let ds = parse_checked(dup_struct).expect_err("duplicate struct arg");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(ds[0].message.contains("passed more than once"), "{ds:?}");

    // 2. Passing struct alongside one of its own fields (both orders)
    let struct_and_field = "struct Pair { a, b }\nstruct Pair p\n\
                            procedure mix(struct Pair x, w)\n  x.a += w\n\
                            procedure main\n  call mix(p, p.a)";
    let ds = parse_checked(struct_and_field).expect_err("struct + field alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0].message.contains("aliases earlier argument `p`"),
        "{ds:?}"
    );

    let field_and_struct = "struct Pair { a, b }\nstruct Pair p\n\
                            procedure mix(w, struct Pair x)\n  x.a += w\n\
                            procedure main\n  call mix(p.b, p)";
    let ds = parse_checked(field_and_struct).expect_err("field + struct alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0].message.contains("aliases earlier argument `p.b`"),
        "{ds:?}"
    );

    // 3. Same field passed twice vs disjoint fields allowed
    let same_field = "struct Pair { a, b }\nstruct Pair p\n\
                      procedure add(x, y)\n  x += y\n\
                      procedure main\n  call add(p.a, p.a)";
    assert_eq!(codes_of(same_field), [Code::AliasedArgument]);

    let disjoint_fields = "struct Pair { a, b }\nstruct Pair p\n\
                           procedure add(x, y)\n  x += y\n\
                           procedure main\n  call add(p.a, p.b)";
    parse_checked(disjoint_fields).expect("disjoint fields allowed");

    // 4. Forwarding struct param alongside its own field inside a parameterized proc
    let fwd_alias = "struct Pair { a, b }\nstruct Pair p\n\
                     procedure inner(struct Pair x, w)\n  x.a += w\n\
                     procedure outer(struct Pair s)\n  call inner(s, s.a)\n\
                     procedure main\n  call outer(p)";
    assert_eq!(codes_of(fwd_alias), [Code::AliasedArgument]);

    // 5. Direct and transitive global struct/field aliasing
    let global_touch_struct = "struct Pair { a, b }\nstruct Pair p\n\
                               procedure touch\n  p.a += 1\n\
                               procedure f(struct Pair s)\n  call touch; s.b += 1\n\
                               procedure main\n  call f(p)";
    let ds = parse_checked(global_touch_struct).expect_err("global struct field alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0].message.contains("aliases struct field `p.a`"),
        "{ds:?}"
    );

    // callee passes global struct `p` to helper; caller passes `p.a`
    let via_whole_global = "struct Pair { a, b }\nstruct Pair p\n\
                            procedure h(struct Pair s)\n  s.b += 1\n\
                            procedure f(w)\n  call h(p); w += 1\n\
                            procedure main\n  call f(p.a)";
    assert_eq!(codes_of(via_whole_global), [Code::AliasedArgument]);

    // disjoint global field access: callee touches only `p.b`, caller passes `p.a` -> allowed
    let disjoint_global_field = "struct Pair { a, b }\nstruct Pair p\n\
                                 procedure f(w)\n  p.b += 1; w += 1\n\
                                 procedure main\n  call f(p.a)";
    parse_checked(disjoint_global_field).expect("disjoint global field allowed");

    // 6. Struct parameter recursion takes homes; an array field is refused
    let rec = "struct Pair { a, b }\nstruct Pair p\n\
               procedure f(struct Pair s)\n  call f(s)\n\
               procedure main\n  call f(p)";
    parse_checked(rec).expect("record of scalars recursion");
    let rec = "struct Buf { a, array d[2] }\nstruct Buf p\n\
               procedure f(struct Buf s)\n  call f(s)\n\
               procedure main\n  call f(p)";
    assert_eq!(codes_of(rec), [Code::ParamRecursion]);
}
