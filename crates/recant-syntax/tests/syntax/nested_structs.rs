//! Tests for nested `struct` fields and fixed-length `array` fields inside
//! `struct` definitions (#1058).

use recant_syntax::contracts;
use recant_syntax::diag::Code;
use recant_syntax::lower::lower;
use recant_syntax::{parse, parse_checked, parse_file_checked};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "recant-nested-struct-{tag}-{}-{id}",
            std::process::id()
        ));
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

fn same(sugar: &str, core: &str) {
    let a = parse(sugar).unwrap_or_else(|d| panic!("{sugar}\n{d:?}"));
    let b = parse(core).unwrap_or_else(|d| panic!("{core}\n{d:?}"));
    assert_eq!(a.unspanned(), b.unspanned(), "{sugar}");
    assert_eq!(lower(&a).expect("a"), lower(&b).expect("b"), "{sugar}");
}

#[test]
fn nested_structs_and_array_fields_lower_in_declaration_order() {
    same(
        "struct Header { id, array tag[2] }\n\
         struct Frame { struct Header hdr, array data[3], crc }\n\
         struct Frame f\n\
         x\n\
         procedure main\n\
           f.hdr.id += 1;\n\
           x <=> f.hdr.tag[1];\n\
           f.data[0] += x;\n\
           f.crc ^= f.hdr.id",
        "f__hdr__id f__crc x\n\
         array f__hdr__tag[2]\n\
         array f__data[3]\n\
         procedure main\n\
           f__hdr__id += 1;\n\
           x <=> f__hdr__tag[1];\n\
           f__data[0] += x;\n\
           f__crc ^= f__hdr__id",
    );
}

#[test]
fn three_level_nested_struct_specialization_and_uncall_symmetry() {
    let src = "\
struct Leaf { x, array buf[2] }
struct Mid { struct Leaf leaf, y }
struct Top { struct Mid mid, z }
struct Top t
k

procedure step_leaf(struct Leaf l, v)
  l.x += v;
  l.buf[0] ^= l.x

procedure step_mid(struct Mid md, v)
  call step_leaf(md.leaf, v);
  md.y += 1

procedure step_top(struct Top p, v)
  call step_mid(p.mid, v);
  p.z += p.mid.y

procedure main
  call step_top(t, k);
  uncall step_leaf(t.mid.leaf, k)
";
    let prog = parse_checked(src).expect("3-level specialization succeeds");
    // Direct call `t.mid.leaf` and nested call `m.leaf` share one specialization.
    let leaf_specs: Vec<&str> = prog
        .procs
        .iter()
        .map(|p| p.name.text.as_str())
        .filter(|n| n.starts_with("step_leaf__"))
        .collect();
    assert_eq!(
        leaf_specs,
        vec!["step_leaf__t__mid__leaf_k"],
        "shared specialization across nested and direct calls"
    );
}

#[test]
fn array_only_struct_works_and_enforces_aliasing() {
    let ok = "\
struct PairBuf { array a[2], array b[2] }
struct PairBuf p
x

procedure mix(array u[2], array v[2], s)
  s ^= u[0];
  v[1] += s;
  s ^= u[0]

procedure main
  call mix(p.a, p.b, x)
";
    parse_checked(ok).expect("array-only struct works");

    let aliased = "\
struct PairBuf { array a[2], array b[2] }
struct PairBuf p

procedure dup(struct PairBuf s, array u[2])
  u[0] += 1;
  s.b[0] += 1

procedure main
  call dup(p, p.a)
";
    let ds = parse_checked(aliased).expect_err("p and p.a alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
}

#[test]
fn l2_disjoint_aliasing_covers_nested_substructs_arrays_and_globals() {
    let base = "\
struct Header { id, array tag[2] }
struct Frame { struct Header hdr, array data[4], crc }
struct Frame f

procedure take_both(struct Frame fr, struct Header h)
  fr.crc += 1;
  h.id += 1

procedure take_frame_arr(struct Frame fr, array d[4])
  fr.crc += 1;
  d[0] += 1

procedure take_hdr_tag(struct Header h, array t[2])
  h.id += 1;
  t[0] += 1

procedure take_hdr_arr(struct Header h, array d[4])
  h.id += 1;
  d[0] += 1

procedure wrap_bad(struct Frame fr)
  call take_hdr_tag(fr.hdr, fr.hdr.tag)

procedure touch_global_data(struct Frame fr)
  f.data[0] += 1;
  fr.crc += 1
";

    for (tag, main_body) in [
        ("frame and sub-struct", "call take_both(f, f.hdr)"),
        ("frame and array field", "call take_frame_arr(f, f.data)"),
        (
            "sub-struct and its array",
            "call take_hdr_tag(f.hdr, f.hdr.tag)",
        ),
        ("nested param aliasing", "call wrap_bad(f)"),
        ("global struct array alias", "call touch_global_data(f)"),
    ] {
        let src = format!("{base}\nprocedure main\n  {main_body}\n");
        let ds = parse_checked(&src).expect_err(tag);
        assert!(
            ds.iter().any(|d| d.code == Code::AliasedArgument),
            "{tag}: expected AliasedArgument, got {ds:?}"
        );
    }

    // Disjoint sibling sub-struct and array field are allowed!
    let ok = format!("{base}\nprocedure main\n  call take_hdr_arr(f.hdr, f.data)\n");
    let ok_clean = ok.replace(
        "procedure wrap_bad(struct Frame fr)\n  call take_hdr_tag(fr.hdr, fr.hdr.tag)\n",
        "",
    );
    parse_checked(&ok_clean).expect("disjoint f.hdr and f.data allowed");
}

#[test]
fn global_array_field_aliasing_reports_surface_field_name() {
    let src = "\
struct Box { array data[2], x }
struct Box b

procedure poke(array a[2])
  b.data[0] += 1;
  a[1] += 1

procedure main
  call poke(b.data)
";
    let ds = parse_checked(src).expect_err("global array field alias");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::AliasedArgument);
    assert!(
        ds[0].message.contains("`b.data`"),
        "expected surface field name `b.data`, got: {}",
        ds[0].message
    );
}

#[test]
fn struct_definition_and_kind_errors_are_diagnosed_cleanly() {
    let cases = [
        (
            "recursive struct",
            "struct Node { struct Node next }\nx\nprocedure main\n  x += 1\n",
            Code::UnknownStruct,
            "cannot contain itself",
        ),
        (
            "undefined nested struct",
            "struct Outer { struct Missing sub }\nx\nprocedure main\n  x += 1\n",
            Code::UnknownStruct,
            "unknown struct type `Missing`",
        ),
        (
            "zero-length array field",
            "struct Bad { array a[0], x }\nstruct Bad b\nprocedure main\n  b.x += 1\n",
            Code::ArraySize,
            "length at least 1",
        ),
        (
            "invalid const array field",
            "struct Bad { array a[NOPE], x }\nstruct Bad b\nprocedure main\n  b.x += 1\n",
            Code::InvalidConst,
            "not a declared const",
        ),
        (
            "array memory overflow across struct fields",
            "const BIG = 0x80000000\nstruct Chunk { array a[BIG] }\nstruct Chunk c1\nstruct Chunk c2\nx\nprocedure main\n  x += 1\n",
            Code::ArraySize,
            "past 2^32 - 1",
        ),
        (
            "raw memory mix with struct array field",
            "struct Buf { array data[4] }\nstruct Buf b\nx\nprocedure main\n  x <=> m[0]\n",
            Code::RawMemoryMix,
            "cannot be mixed",
        ),
        (
            "raw memory mix with struct-array parameter only",
            "struct Buf { array data[4] }\nx\nprocedure f(struct Buf b)\n  b.data[0] += 1\nprocedure main\n  x <=> m[0]\n",
            Code::RawMemoryMix,
            "cannot be mixed",
        ),
        (
            "array field used as scalar",
            "struct Buf { array data[4] }\nstruct Buf b\nprocedure main\n  b.data += 1\n",
            Code::ArrayKind,
            "cannot be used as a scalar variable",
        ),
        (
            "nested struct used as scalar",
            "struct Inner { x }\nstruct Outer { struct Inner sub }\nstruct Outer o\nprocedure main\n  o.sub += 1\n",
            Code::StructKind,
            "cannot be used as a scalar variable",
        ),
        (
            "index scalar field",
            "struct Inner { x }\nstruct Outer { struct Inner sub }\nstruct Outer o\nprocedure main\n  o.sub.x[0] += 1\n",
            Code::ArrayKind,
            "is a scalar variable, not an array",
        ),
        (
            "index struct field",
            "struct Inner { x }\nstruct Outer { struct Inner sub }\nstruct Outer o\nprocedure main\n  o.sub[0] += 1\n",
            Code::ArrayKind,
            "is a struct, not an array",
        ),
        (
            "dot on scalar field",
            "struct Inner { x }\nstruct Outer { struct Inner sub }\nstruct Outer o\nprocedure main\n  o.sub.x.y += 1\n",
            Code::StructKind,
            "is a scalar field, not a struct",
        ),
        (
            "dot on array field",
            "struct Buf { array data[4] }\nstruct Buf b\nprocedure main\n  b.data.x += 1\n",
            Code::StructKind,
            "is an array field, not a struct",
        ),
        (
            "unknown nested field",
            "struct Inner { x }\nstruct Outer { struct Inner sub }\nstruct Outer o\nprocedure main\n  o.sub.nope += 1\n",
            Code::UnknownField,
            "struct `Inner` has no field `nope`",
        ),
    ];

    for (tag, src, want_code, want_msg) in cases {
        let ds = parse_checked(src).expect_err(tag);
        assert!(
            ds.iter()
                .any(|d| d.code == want_code && d.message.contains(want_msg)),
            "{tag}: expected {want_code:?} containing `{want_msg}`, got {ds:?}"
        );
    }
}

#[test]
fn lowered_struct_array_and_substruct_names_are_hidden_and_collision_safe() {
    let hide_arr = "\
struct Buf { array data[2] }
struct Buf b
procedure main
  b__data[0] += 1
";
    let ds = parse_checked(hide_arr).expect_err("direct b__data[0] refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::Undeclared);
    assert!(ds[0].message.contains("access it via `b.data`"));

    let hide_arg = "\
struct Buf { array data[2] }
struct Buf b
procedure clear(array a[2])
  a[0] += 1
procedure main
  call clear(b__data)
";
    let ds = parse_checked(hide_arg).expect_err("direct call clear(b__data) refused");
    assert_eq!(ds.len(), 1, "must report once: {ds:?}");
    assert_eq!(ds[0].code, Code::Undeclared);

    let collision = "\
struct Inner { a }
struct Outer { struct Inner sub, sub__a }
struct Outer s
s__sub
procedure main
  s.sub.a += 1;
  s.sub__a += 2;
  s__sub += 3
";
    let p = parse_checked(collision).expect("slot collisions suffixed cleanly");
    assert_eq!(p.vars.len(), 3);
}

#[test]
fn omitted_fi_respects_nested_struct_field_precision() {
    let ok = "\
struct Header { id, len, array tag[2] }
struct Frame { struct Header hdr, array data[2] }
struct Frame f

procedure bump_len(struct Header h)
  h.len += 1

procedure bump_frame(struct Frame fr)
  call bump_len(fr.hdr);
  fr.data[0] += 1

procedure main
  if f.hdr.id then
    call bump_frame(f)
  fi;
  if f.hdr.len then
    f.data[0] += 1
  fi
";
    parse_checked(ok).expect("disjoint nested field and array writes allowed");

    let bad = "\
struct Header { id, len, array tag[2] }
struct Frame { struct Header hdr, array data[2] }
struct Frame f

procedure bump_len(struct Header h)
  h.len += 1

procedure bump_frame(struct Frame fr)
  call bump_len(fr.hdr)

procedure main
  if f.hdr.len then
    call bump_frame(f)
  fi
";
    let ds = parse_checked(bad).expect_err("bump_frame writes f.hdr.len");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, Code::IfConditionWrite);
    assert!(ds[0].message.contains("`f.hdr.len`"), "{}", ds[0].message);
}

#[test]
fn contracts_support_nested_struct_and_array_fields_and_reject_hidden_names() {
    let ok = "\
struct Header { id, array tag[2] }
struct Frame { struct Header hdr, array data[2] }
struct Frame f

procedure step(struct Frame fr)
  requires fr.hdr.id == 1
  ensures fr.hdr.tag[0] == old(fr.hdr.tag[0]) + 1
  ensures fr.data[1] == old(fr.data[1]) + fr.hdr.id
  fr.hdr.tag[0] += 1;
  fr.data[1] += fr.hdr.id

procedure main
  requires f.hdr.id == 1
  ensures f.hdr.tag[0] == old(f.hdr.tag[0]) + 1
  call step(f)
";
    let c = contracts::parse(ok).expect("contracts with nested struct/array fields");
    assert_eq!(c.contracts.len(), 2);
    let subj = c.subject(&c.contracts[0]).expect("template builds");
    assert!(
        subj.arrays.len() >= 4,
        "global + template array regions present: {:?}",
        subj.arrays
    );

    let bad_hidden = "\
struct Buf { array data[2] }
struct Buf b
procedure main
  requires b__data[0] == 0
  b.data[0] += 1
";
    let ds = contracts::parse(bad_hidden).expect_err("hidden array field in contract");
    assert_eq!(ds[0].code, Code::ContractScope);
}

#[test]
fn multi_file_imports_propagate_nested_structs_and_array_fields() {
    let dir = TempDir::new("imports");
    dir.write(
        "header.rc",
        "const TAG = 2\nstruct Header { id, array tag[TAG] }\nprocedure bump_hdr(struct Header h)\n  h.id += 1;\n  h.tag[0] += h.id\n",
    );
    dir.write(
        "frame.rc",
        "import \"header.rc\"\nstruct Frame { struct Header hdr, array data[2] }\nprocedure run_frame(struct Frame fr)\n  call bump_hdr(fr.hdr);\n  fr.data[0] += fr.hdr.id\n",
    );
    let main = dir.write(
        "main.rc",
        "import \"frame.rc\"\nstruct Frame f\nprocedure main\n  call run_frame(f)\n",
    );
    let src = fs::read_to_string(&main).unwrap();
    parse_file_checked(&main, &src).expect("multi-file nested struct + array fields");

    let unused_import_mix = dir.write(
        "unused_import_mix.rc",
        "import \"frame.rc\"\nx\nprocedure main\n  x <=> m[0]\n",
    );
    // `frame.rc` defines a struct with arrays, not instantiated and no reachable proc using it.
    let mix_src = fs::read_to_string(&unused_import_mix).unwrap();
    parse_file_checked(&unused_import_mix, &mix_src)
        .expect("unused imported array-struct allows m[0]");

    let bad_mix_used = dir.write(
        "bad_mix_used.rc",
        "import \"frame.rc\"\nstruct Frame f\nx\nprocedure main\n  call run_frame(f);\n  x <=> m[0]\n",
    );
    let mix_used_src = fs::read_to_string(&bad_mix_used).unwrap();
    let ds = parse_file_checked(&bad_mix_used, &mix_used_src).expect_err("m[0] with struct array");
    assert!(ds.iter().any(|d| d.code == Code::RawMemoryMix), "{ds:?}");
}

#[test]
fn exponential_nested_struct_dag_and_total_leaf_explosion_are_bounded() {
    // 23-line binary DAG (2^22 leaves if expanded) must be refused immediately with TooDeep.
    let mut dag = String::from("struct T0 { x }\n");
    for n in 1..=22 {
        dag.push_str(&format!(
            "struct T{n} {{ struct T{} a, struct T{} b }}\n",
            n - 1,
            n - 1
        ));
    }
    dag.push_str("struct T22 boom\nprocedure main\n  skip\n");
    let ds = parse_checked(&dag).expect_err("exponential struct DAG refused");
    assert_eq!(ds.len(), 1, "single TooDeep with no cascade: {ds:?}");
    assert_eq!(ds[0].code, Code::TooDeep);
    assert!(ds[0].message.contains("leaf fields"), "{}", ds[0].message);

    // Many instances of a valid 1024-leaf struct must also stay bounded.
    let mut many = String::from("struct T0 { x }\n");
    for n in 1..=10 {
        many.push_str(&format!(
            "struct T{n} {{ struct T{} a, struct T{} b }}\n",
            n - 1,
            n - 1
        ));
    }
    for k in 0..10 {
        many.push_str(&format!("struct T10 v{k}\n"));
    }
    many.push_str("procedure main\n  skip\n");
    let ds = parse_checked(&many).expect_err("total struct leaves cap enforced");
    assert!(
        ds.iter().all(|d| d.code == Code::TooDeep),
        "expected only TooDeep diagnostics: {ds:?}"
    );

    // Invalid-field binary DAG (0 leaves if unchecked) must stop without OOM or exponential time.
    let mut bad_dag = String::from("struct T0 { struct Missing zz }\n");
    for n in 1..=26 {
        bad_dag.push_str(&format!(
            "struct T{n} {{ struct T{} a, struct T{} b }}\n",
            n - 1,
            n - 1
        ));
    }
    bad_dag
        .push_str("struct T26 boom\nprocedure f(struct T26 p)\n  skip\nprocedure main\n  skip\n");
    let ds = parse_checked(&bad_dag).expect_err("invalid-field DAG refused cleanly");
    assert_eq!(ds.len(), 1, "single UnknownStruct with no cascade: {ds:?}");
    assert_eq!(ds[0].code, Code::UnknownStruct);

    // Deep linear single-leaf chain must stop at MAX_STRUCT_DEPTH without quadratic OOM.
    let mut chain = String::from("struct T0 { x }\n");
    for n in 1..=2000 {
        chain.push_str(&format!("struct T{n} {{ struct T{} a }}\n", n - 1));
    }
    chain.push_str("struct T2000 v\nprocedure main\n  skip\n");
    let ds = parse_checked(&chain).expect_err("deep linear struct chain refused");
    assert_eq!(ds.len(), 1, "single TooDeep with no cascade: {ds:?}");
    assert_eq!(ds[0].code, Code::TooDeep);
    assert!(ds[0].message.contains("levels deep"), "{}", ds[0].message);
}
