use crate::bindgen_native as native;

use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

fn words(values: &[u64]) -> Vec<u32> {
    values
        .iter()
        .flat_map(|&x| [x as u32, (x >> 32) as u32])
        .collect()
}

#[test]
fn different_widths_match_rust_in_both_directions_and_engines() {
    let file = Temp::with(
        "wide.rc",
        r#"
u64 a
u64 b
u64 k
i64 signed_source
u64 sum
u64 product
u64 shifted
u64 right
i64 signed_right
u64 rotated
u64 other_rotation
u64 bits

procedure main
  sum += a + b;
  sum -= 1;
  product ^= a * b;
  shifted ^= a << k;
  right ^= a >> k;
  signed_right ^= signed_source >>$ k;
  rotated rotl= k;
  other_rotation rotr= k;
  bits ^= (~a & b) | (a ^ b);
  assert signed_source <$ 0;
  assert a >= b;
  assert a != b;
  assert -1 >$ signed_source;
  assert signed_source <$ -1;
  assert 0xFFFF_FFFF + 1 < a
"#,
    );
    let path = file.path().to_str().unwrap();
    let a = 0x8fed_cba9_ffff_ffffu64;
    let b = 0x1020_3040_0000_0001u64;
    let s = i64::MIN + 7;
    for k in [0, 1, 31, 32, 33, 63, 64, 0x1_0000_0001] {
        let initial = words(&[a, b, k, s as u64, 0, 0, 0, 0, 0, a, a, 0]);
        let width = u32::try_from(k).unwrap_or(u32::MAX);
        let expected = words(&[
            a,
            b,
            k,
            s as u64,
            a.wrapping_add(b).wrapping_sub(1),
            a.wrapping_mul(b),
            a.checked_shl(width).unwrap_or(0),
            a.checked_shr(width).unwrap_or(0),
            (s >> width.min(63)) as u64,
            a.rotate_left(k as u32),
            a.rotate_right(k as u32),
            (!a & b) | (a ^ b),
        ]);
        assert_eq!(
            native::golden(path, &initial, false, 32, 32),
            Outcome::Ok(expected.clone()),
            "shift {k}"
        );
        assert_eq!(
            native::golden(path, &expected, true, 32, 32),
            Outcome::Ok(initial),
            "shift {k}"
        );
    }
}

#[test]
fn array_lanes_and_scopes_use_the_same_word_order_as_parameters() {
    let file = Temp::with(
        "wide-array.rc",
        r#"
struct Record { u64 total, array i64 signed_cells[1] }
struct Record r
u64 acc
u32 offset
array u8 bytes[2]
array u64 cells[2]
const BYTES = b" \xFF"

procedure move(u64 value, struct Record rec, array u64 table[2], u32 at)
  table[at] += 0xFFFF_FFFF;
  value <=> table[at];
  rec.total += value;
  rec.signed_cells[0] -= -9223372036854775808

procedure main
  bytes += BYTES;
  bytes -= b" \xFF";
  call move(acc, r, cells, offset);
  local u64 scratch = 0xA_BCDE_F012 do
    with let u64 saved = scratch do r.total ^= saved end
  delocal scratch = 0xA_BCDE_F012;
  acc ^= BYTES[1];
  park acc;
  wake acc
"#,
    );
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let program =
        recant_syntax::parse_checked(&std::fs::read_to_string(file.path()).unwrap()).unwrap();
    let mut start = vec![0; program.vars.len()];
    start[4] = 1;
    start.extend([1, 0, 0, 0, 0, 0, 1, 0]);
    let mut end = start.clone();
    end[0] = 0xbcde_f012;
    end[1] = 11;
    end[2] = 255;
    end[3] = 1;
    end[program.vars.len() + 1] = 0x8000_0000;
    end[program.vars.len() + 6] = 0;
    end[program.vars.len() + 7] = 0;
    assert_eq!(
        native::golden(path, &start, false, 64, 64),
        Outcome::Ok(end.clone())
    );
    assert_eq!(native::golden(path, &end, true, 64, 64), Outcome::Ok(start));
}

#[test]
fn match_runs_distinct_variants_and_preserves_transitions_in_a_with_setup() {
    let example = examples_dir().join("scoped/tagged_state.rc");
    let path = example.to_str().unwrap();
    for args in [
        vec!["test", "--engine", "both", path],
        vec!["lint", path],
        vec!["cost", path],
        vec!["fuzz", path, "--engine", "both", "--iterations", "64"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let doc = recant(&["doc", path, "--json"]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    assert!(
        doc.out.contains("\"variants\":[\"Idle\",\"Value(u64)\""),
        "{doc:?}"
    );
    for lang in ["c", "rust"] {
        let bindgen = recant(&["bindgen", path, "--lang", lang]);
        assert_eq!(bindgen.code, Exit::Ok, "{bindgen:?}");
        assert!(bindgen.out.contains("State"), "{bindgen:?}");
    }

    let transition = Temp::with(
        "transition.rc",
        r#"
enum Mode { Idle, Active(u32) }
struct Control { enum Mode mode }
struct Control control
u32 output
procedure main
  with match control.mode {
    Mode::Idle => { control.mode.tag ^= Mode::Active },
    Mode::Active(value) => { value += 1 },
  } do
    output ^= control.mode.tag
  end
"#,
    );
    let path = transition.path().to_str().unwrap();
    for (start, end) in [([0, 4, 0, 0], [0, 4, 1, 0]), ([1, 4, 0, 0], [1, 4, 1, 0])] {
        assert_eq!(
            native::golden(path, &start, false, 32, 32),
            Outcome::Ok(end.to_vec())
        );
        assert_eq!(
            native::golden(path, &end, true, 32, 32),
            Outcome::Ok(start.to_vec())
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn native_host_bindings_pack_wide_records_arrays_and_carry() {
    let example = Temp::with(
        "wide-host.rc",
        r#"
struct Packet { i64 signed_word, array u64 cells[2] }
struct Packet packet
u64 value
procedure main
  value += 1;
  packet.signed_word -= 1;
  value <=> packet.cells[1]
"#,
    );
    let path = example.path().to_str().unwrap();
    for (lang, body) in [
        (
            "c",
            r#"
KernelState s = {0};
s.value = UINT32_MAX;
s.packet.signed_word = INT64_MIN;
s.packet.cells[1] = UINT64_MAX;
assert(kernel_forward(&s) == 0);
assert(s.value == UINT64_MAX && s.packet.signed_word == INT64_MAX && s.packet.cells[1] == (UINT64_C(1) << 32));
assert(kernel_backward(&s) == 0);
assert(s.value == UINT32_MAX && s.packet.signed_word == INT64_MIN && s.packet.cells[1] == UINT64_MAX);
"#,
        ),
        (
            "rust",
            r#"
let mut s = KernelState::default();
s.value = u64::from(u32::MAX);
s.packet.signed_word = i64::MIN;
s.packet.cells[1] = u64::MAX;
assert_eq!(kernel_forward(&mut s), Ok(()));
assert_eq!((s.value, s.packet.signed_word, s.packet.cells[1]), (u64::MAX, i64::MAX, 1 << 32));
assert_eq!(kernel_backward(&mut s), Ok(()));
assert_eq!((s.value, s.packet.signed_word, s.packet.cells[1]), (u64::from(u32::MAX), i64::MIN, u64::MAX));
"#,
        ),
    ] {
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        native::compile(lang, &result.out, body);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn bindgen_wide_comparisons_and_high_carry_compile_strictly() {
    let example = Temp::with(
        "wide-cmp-carry.rc",
        r#"
u64 x
i64 y
u32 hit
procedure main
  if x < 10 then hit += 1 else skip fi x < 10;
  if x <= 0xFFFFFFFF then hit += 2 else skip fi x <= 0xFFFFFFFF;
  if y <$ 0 then hit += 4 else skip fi y <$ 0;
  x += 0x100000000
"#,
    );
    let path = example.path().to_str().unwrap();
    for (lang, body) in [
        (
            "c",
            r#"
KernelState s = {0};
s.x = 5;
s.y = -3;
assert(kernel_forward(&s) == 0);
assert(s.hit == 7 && s.x == (UINT64_C(1) << 32) + 5);
assert(kernel_backward(&s) == 0);
assert(s.hit == 0 && s.x == 5 && s.y == -3);
"#,
        ),
        (
            "rust",
            r#"
let mut s = KernelState::default();
s.x = 5;
s.y = -3;
assert_eq!(kernel_forward(&mut s), Ok(()));
assert_eq!((s.hit, s.x), (7, (1u64 << 32) + 5));
assert_eq!(kernel_backward(&mut s), Ok(()));
assert_eq!((s.hit, s.x, s.y), (0, 5, -3));
"#,
        ),
    ] {
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        native::compile(lang, &result.out, body);
    }
}

#[test]
fn lint_ignores_synthesized_array_scratch_slots() {
    let steps = vec!["x += 1"; 60].join(";\n  ");
    for (name, src) in [
        (
            "wide-arr-lint.rc",
            format!("array u64 a[2]\nu32 x\nprocedure main\n  a[0] += 1;\n  {steps}\n"),
        ),
        (
            "byte-arr-lint.rc",
            format!("array u8 a[4]\nu32 x\nprocedure main\n  a ^= b\"abcd\";\n  {steps}\n"),
        ),
    ] {
        let file = Temp::with(name, &src);
        let result = recant(&["lint", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Ok, "{name}: {result:?}");
    }
}

#[test]
fn wide_polymorphic_literal_shifts_and_unsigned_negate_checks() {
    let ok = Temp::with(
        "wide-lit-shift.rc",
        r#"
u64 mask
u64 out
i64 signed_out
u32 n
procedure main
  out ^= mask & (1 << n);
  signed_out ^= -1 >>$ n
// run: [0xFFFFFFFF, 0xFFFFFFFF, 0, 0, 0, 0, 33] -> [0xFFFFFFFF, 0xFFFFFFFF, 0, 2, 0xFFFFFFFF, 0xFFFFFFFF, 33]
"#,
    );
    let result = recant(&["test", ok.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");

    let bad = Temp::with(
        "wide-neg-unsigned.rc",
        "u64 a\nu64 b\nprocedure main\n  b += -a\n",
    );
    let result = recant(&["check", bad.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(result.err.contains("R-WF-027"), "{result:?}");
}
