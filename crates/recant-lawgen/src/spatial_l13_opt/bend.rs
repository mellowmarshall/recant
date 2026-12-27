use super::{OptLawError::*, Result};
use crate::Generated;
use std::collections::BTreeMap;
use std::fmt::Write;

type Slots = [&'static str; 9];
type Moves = BTreeMap<&'static str, Vec<(usize, usize)>>;

const FIELDS: Slots = ["a", "b", "i", "j", "r", "u", "v", "x", "y"];

fn batch(slots: Slots) -> String {
    format!("Batch{{{}}}", slots.join(", "))
}

fn apply(mut slots: Slots, moves: &[(usize, usize)]) -> Slots {
    for &(a, b) in moves {
        slots.swap(a, b);
    }
    slots
}

fn definitions(moves: &Moves) -> String {
    let fields = FIELDS.map(|v| format!("{v}: Nat")).join(", ");
    let mut text = format!("import Base\n\ntype Network is Data:\n  Batch{{{fields}}}\n");
    for (op, swaps) in moves {
        writeln!(
            text,
            "\ndef {op}(s: Network) -> Network:\n  match s:\n    case {}:\n      {}",
            batch(FIELDS),
            batch(apply(FIELDS, swaps))
        )
        .unwrap();
    }
    text
}

fn path(moves: &Moves, ops: &[&str], input: Slots) -> (String, Slots) {
    ops.iter()
        .fold((batch(input), input), |(text, slots), &op| {
            (format!("{op}({text})"), apply(slots, &moves[op]))
        })
}

fn equations(
    g: &mut Generated,
    moves: &Moves,
    id: &str,
    original: &[&str],
    candidate: &[&str],
    input: Slots,
    output: Slots,
) -> Result<()> {
    let args = input.into_iter().filter(|&s| s != "0n").collect::<Vec<_>>();
    let mut emit = |suffix: &str, left: String, right: String| {
        let name = format!("opt_{id}_{suffix}");
        writeln!(g.laws, "\nlaw {name}:").unwrap();
        for arg in &args {
            writeln!(g.laws, "  for +{arg}: Nat").unwrap();
        }
        writeln!(g.laws, "  {{{left} == {right} : Network}}").unwrap();
        writeln!(
            g.proofs,
            "\ndef Laws.{name}({}):\n  {{==}}",
            args.join(", ")
        )
        .unwrap();
        g.count += 1;
    };
    let (a, va) = path(moves, original, input);
    let (b, vb) = path(moves, candidate, input);
    if va != output || vb != output {
        return Err(Mismatch("Bend forward"));
    }
    emit("forward", a, b);
    let inv_a = original.iter().copied().rev().collect::<Vec<_>>();
    let inv_b = candidate.iter().copied().rev().collect::<Vec<_>>();
    let (a, va) = path(moves, &inv_a, output);
    let (b, vb) = path(moves, &inv_b, output);
    if va != input || vb != input {
        return Err(Mismatch("Bend backward"));
    }
    emit("backward", a, b);
    for (suffix, ops, inv) in [
        ("undo_source", original, inv_a),
        ("undo_target", candidate, inv_b),
    ] {
        let round_trip = [ops, inv.as_slice()].concat();
        emit(suffix, path(moves, &round_trip, input).0, batch(input));
    }
    Ok(())
}

#[doc = "Bend equations on clean slots. Each primitive is an involution on Nat payloads."]
#[doc = "Fields are two sources, two input slots, relay, two output slots and two destinations."]
#[doc = "Retiming uses two disjoint local swaps. Z3 also checks modular arithmetic."]
pub fn generate_spatial_l13_opt_bend_laws() -> Result<Generated> {
    let moves = Moves::from([
        ("send_a", vec![(0, 2)]),
        ("send_b", vec![(1, 3)]),
        ("recv_a", vec![(2, 7)]),
        ("recv_b", vec![(3, 8)]),
        ("send_frame", vec![(0, 2), (1, 3)]),
        ("recv_frame", vec![(2, 7), (3, 8)]),
        ("relay_in", vec![(2, 4)]),
        ("relay_out", vec![(4, 5)]),
        ("direct", vec![(0, 5)]),
        ("deliver", vec![(5, 7)]),
        ("swap_left", vec![(0, 1)]),
        ("swap_right", vec![(7, 8)]),
    ]);
    let mut g = Generated {
        laws: definitions(&moves),
        proofs: "import Base\nimport ./LAWS.bend as Laws\n".into(),
        count: 0,
    };
    let mut start = ["0n"; 9];
    let mut end = start;
    start[0] = "a";
    end[7] = "a";
    equations(
        &mut g,
        &moves,
        "contract_relay",
        &["send_a", "relay_in", "relay_out", "deliver"],
        &["direct", "deliver"],
        start,
        end,
    )?;
    start[1] = "b";
    end[8] = "b";
    equations(
        &mut g,
        &moves,
        "coalesce",
        &["send_a", "send_b", "recv_a", "recv_b"],
        &["send_frame", "recv_frame"],
        start,
        end,
    )?;
    let mut swapped = FIELDS;
    swapped.swap(0, 1);
    swapped.swap(7, 8);
    equations(
        &mut g,
        &moves,
        "retime_swap",
        &["swap_left", "swap_right"],
        &["swap_right", "swap_left"],
        FIELDS,
        swapped,
    )?;
    Ok(g)
}
