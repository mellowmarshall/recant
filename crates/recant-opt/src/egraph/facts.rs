use crate::egraph::{Id, Node, find_in};
use recant_mir::eval::shift;
use recant_mir::ir::{BinOp, ShiftOp};

/// The class `g` a word is 0 unless `g`'s word is in `keys`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    /// The class.
    pub on: Id,
    /// The words, ascending.
    pub keys: Vec<u32>,
}

/// What is known of a class's word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The word, when it is known.
    pub word: Option<u32>,
    /// The bits it never sets.
    pub zeros: u32,
    /// Its guard.
    pub guard: Option<Guard>,
}

fn low(n: u32) -> u32 {
    match n {
        0 => 0,
        n => u32::MAX >> (32 - n.min(32)),
    }
}

fn tighter(a: Option<&Guard>, b: Option<&Guard>) -> Option<Guard> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.keys.len() < x.keys.len() { y } else { x }.clone()),
        (x, y) => x.or(y).cloned(),
    }
}

fn known(w: u32) -> Facts {
    Facts {
        word: Some(w),
        zeros: !w,
        guard: None,
    }
}

pub(super) fn make(parent: &[Id], facts: &[Facts], n: &Node) -> Facts {
    let of = |a: Id| &facts[find_in(parent, a)];
    match *n {
        Node::Lit(k) => known(k),
        Node::Val(_) => Facts::default(),
        Node::Bin(op, a, b) => {
            let (fa, fb) = (of(a), of(b));
            if let Some(w) = fa.word.zip(fb.word).and_then(|(x, y)| op.word(x, y)) {
                return known(w);
            }
            let both = || match (&fa.guard, &fb.guard) {
                (Some(x), Some(y)) if find_in(parent, x.on) == find_in(parent, y.on) => {
                    let mut keys = [x.keys.as_slice(), y.keys.as_slice()].concat();
                    keys.sort_unstable();
                    keys.dedup();
                    Some(Guard { on: x.on, keys })
                }
                _ => None,
            };
            let ones = |z: u32| z.trailing_ones();
            let (zeros, guard) = match op {
                BinOp::And => (
                    fa.zeros | fb.zeros,
                    tighter(fa.guard.as_ref(), fb.guard.as_ref()),
                ),
                BinOp::Mul => (
                    low(ones(fa.zeros) + ones(fb.zeros)),
                    tighter(fa.guard.as_ref(), fb.guard.as_ref()),
                ),
                BinOp::Or | BinOp::Xor => (fa.zeros & fb.zeros, both()),
                BinOp::Add | BinOp::Sub => (low(ones(fa.zeros & fb.zeros)), both()),
                BinOp::Eq => {
                    let on = |g: Id, k: u32| Guard {
                        on: find_in(parent, g),
                        keys: vec![k],
                    };
                    let g = match (fa.word, fb.word) {
                        (_, Some(k)) => Some(on(a, k)),
                        (Some(k), None) => Some(on(b, k)),
                        (None, None) => None,
                    };
                    (!1, g)
                }
                BinOp::Lt => (!1, None),
                _ => (0, None),
            };
            Facts {
                word: None,
                zeros,
                guard,
            }
        }
        Node::Not(a) => match of(a).word {
            Some(w) => known(u32::from(w == 0)),
            None => Facts {
                word: None,
                zeros: !1,
                guard: Some(Guard {
                    on: find_in(parent, a),
                    keys: vec![0],
                }),
            },
        },
        Node::Wide(lane, args) => match args.map(|a| of(a).word) {
            [Some(a0), Some(a1), Some(b0), Some(b1)] => lane
                .word([a0, a1, b0, b1])
                .map_or_else(Facts::default, known),
            _ => Facts::default(),
        },
        Node::Shift(op, a, k) => {
            let fa = of(a);
            if let Some(w) = fa.word {
                return known(shift(op, w, k));
            }
            let zeros = match (op, k >= 32) {
                (_, true) => u32::MAX,
                (ShiftOp::Left, false) => (fa.zeros << k) | low(k),
                (ShiftOp::Right, false) => (fa.zeros >> k) | !(u32::MAX >> k),
            };
            Facts {
                word: None,
                zeros,
                guard: fa.guard.clone(),
            }
        }
    }
}

pub(super) fn merge(parent: &[Id], conflict: &mut bool, into: &mut Facts, other: &Facts) {
    if let (Some(x), Some(y)) = (into.word, other.word)
        && x != y
    {
        *conflict = true;
    }
    into.word = into.word.or(other.word);
    into.zeros |= other.zeros;
    match (&mut into.guard, &other.guard) {
        (Some(x), Some(y)) if find_in(parent, x.on) == find_in(parent, y.on) => {
            x.on = find_in(parent, x.on);
            x.keys.retain(|k| y.keys.contains(k));
        }
        (Some(x), Some(y)) if y.keys.len() < x.keys.len() => *x = y.clone(),
        (None, Some(y)) => into.guard = Some(y.clone()),
        _ => {}
    }
}

pub(super) fn disjoint(parent: &[Id], facts: &[Facts], a: Id, b: Id) -> bool {
    let (fa, fb) = (&facts[find_in(parent, a)], &facts[find_in(parent, b)]);
    if fa.zeros | fb.zeros == u32::MAX {
        return true;
    }
    match (&fa.guard, &fb.guard) {
        (Some(x), Some(y)) => {
            find_in(parent, x.on) == find_in(parent, y.on)
                && !x.keys.iter().any(|k| y.keys.contains(k))
        }
        _ => false,
    }
}
