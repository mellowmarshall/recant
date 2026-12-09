#![doc = "64-bit shifts by compound constant amounts run on R-MIR as the exact 64-bit shift, forward and backward."]

use recant_mir::{interp, ir::Dir, lower, wf};
use recant_syntax::parse_checked;

const INPUTS: [u64; 6] = [
    0,
    1,
    0x8000_0000_0000_0001,
    u64::MAX,
    i64::MIN as u64,
    0x0123_4567_89ab_cdef,
];

const SHIFTS: [(&str, &str); 3] = [("u64", "<<"), ("u64", ">>"), ("i64", ">>$")];

fn expected(op: &str, value: u64, amount: u64) -> u64 {
    match op {
        "<<" => u32::try_from(amount).map_or(0, |k| value.checked_shl(k).unwrap_or(0)),
        ">>" => u32::try_from(amount).map_or(0, |k| value.checked_shr(k).unwrap_or(0)),
        _ => ((value as i64) >> amount.min(63)) as u64,
    }
}

fn shifted(ty: &str, op: &str, amount: &str, generics: &str, value: u64) -> u64 {
    let text = format!(
        "edition \"2027\"\na: {ty}\nout: {ty}\nfn f<const A: u32, const B: u32>(x: &{ty}, y: &mut {ty}) {{ y ^= x {op} ({amount}) }}\nfn main() {{ cant f::<{generics}>(&a, &mut out) }}\n"
    );
    let program = parse_checked(&text).unwrap_or_else(|d| panic!("{text}\n{d:?}"));
    let names: Vec<_> = program.vars.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(names, ["a__lo", "a__hi", "out__lo", "out__hi"], "{text}");
    let module = lower::lower(&program).unwrap();
    let checked = wf::check(&module).unwrap();
    let start = [value as u32, (value >> 32) as u32, 0, 0];
    let end = interp::run(&checked, Dir::Forward, 1000, 1000, &start).unwrap();
    assert_eq!(end[..2], start[..2], "{text}");
    assert_eq!(
        interp::run(&checked, Dir::Backward, 1000, 1000, &end).unwrap(),
        start,
        "{text}"
    );
    u64::from(end[2]) | u64::from(end[3]) << 32
}

#[test]
fn compound_constant_amounts_run_as_the_exact_shift() {
    for (ty, op) in SHIFTS {
        for k in [0u32, 1, 19, 31, 32, 33, 45, 63, 64] {
            let forms = [
                ("A + B", format!("{}, {}", k - k / 2, k / 2)),
                ("64 - A", format!("{}, 0", 64 - k)),
                ("(A * 2) - B", format!("{k}, {k}")),
                ("32 + A - B", format!("{k}, 32")),
                ("(A & 127) + (B - B)", format!("{k}, 7")),
            ];
            for value in INPUTS {
                let want = expected(op, value, k.into());
                let literal = shifted(ty, op, &k.to_string(), "0, 0", value);
                assert_eq!(literal, want, "{value:#x} {op} {k}");
                for (amount, generics) in &forms {
                    let got = shifted(ty, op, amount, generics, value);
                    assert_eq!(got, want, "{value:#x} {op} ({amount}) <{generics}>");
                }
            }
        }
    }
}

#[test]
fn out_of_range_constant_amounts_clear_or_sign_fill() {
    for (ty, op) in SHIFTS {
        for (amount, generics, k) in [
            ("A + B", "64, 1", 65u64),
            ("A * B", "13, 5", 65),
            ("A - B", "0, 1", u64::from(u32::MAX)),
            ("4294967295", "0, 0", u64::from(u32::MAX)),
            ("0x100000000", "0, 0", 1 << 32),
            ("0x100000000 + A", "5, 0", (1 << 32) + 5),
        ] {
            for value in INPUTS {
                let got = shifted(ty, op, amount, generics, value);
                assert_eq!(got, expected(op, value, k), "{value:#x} {op} ({amount})");
            }
        }
    }
}
