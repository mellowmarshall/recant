#![doc = "Peephole fusion of reversible gate runs into single R4LAL-2W macro cells."]

use crate::optical::RevGate;
use crate::r4lal::R4lalCellKind;

fn same_pair(a: (usize, usize), b: (usize, usize)) -> bool {
    a == b || a == (b.1, b.0)
}

fn match_maj(gates: &[RevGate]) -> Option<[usize; 3]> {
    let [
        RevGate::Cnot {
            control: a0,
            target: b,
        },
        RevGate::Cnot {
            control: a1,
            target: c,
        },
        RevGate::Toffoli {
            control1,
            control2,
            target: a2,
        },
        ..,
    ] = *gates
    else {
        return None;
    };
    let ok = a0 == a1 && a0 == a2 && b != c && same_pair((control1, control2), (b, c));
    ok.then_some([a0, b, c])
}

fn match_uma(gates: &[RevGate]) -> Option<[usize; 3]> {
    let [
        RevGate::Toffoli {
            control1,
            control2,
            target: x,
        },
        RevGate::Cnot {
            control: x1,
            target: z,
        },
        RevGate::Cnot {
            control: z1,
            target: y,
        },
        ..,
    ] = *gates
    else {
        return None;
    };
    let ok = x == x1 && z == z1 && y != z && same_pair((control1, control2), (y, z));
    ok.then_some([x, y, z])
}

fn match_mux(gates: &[RevGate]) -> Option<[usize; 3]> {
    let [
        RevGate::Cnot {
            control: a,
            target: b,
        },
        RevGate::Toffoli {
            control1,
            control2,
            target,
        },
        ..,
    ] = *gates
    else {
        return None;
    };
    let s = if control1 == b { control2 } else { control1 };
    let ok = target == a && s != a && s != b && same_pair((control1, control2), (s, b));
    ok.then_some([s, a, b])
}

pub(crate) fn match_fused_cell(gates: &[RevGate]) -> Option<(R4lalCellKind, [usize; 3], usize)> {
    match_maj(gates)
        .map(|l| (R4lalCellKind::CuccaroMaj, l, 3))
        .or_else(|| match_uma(gates).map(|l| (R4lalCellKind::CuccaroUma, l, 3)))
        .or_else(|| match_mux(gates).map(|l| (R4lalCellKind::Mux, l, 2)))
}
