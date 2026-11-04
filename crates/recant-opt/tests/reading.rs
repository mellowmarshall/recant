//! The linear reading (`recant_opt::linear`) against R-MIR's own
//! evaluator (`recant_mir::eval`) on the cases the real programs do not
//! reach: an `|` whose operands can share a bit only through a constant,
//! shifts by 32 or more of values and of constants, rotations by 0, 32 and
//! more, and operators on constants alone. Each expression the reading
//! takes must give the evaluator's word on sampled words; the ones it must
//! refuse are refused.

use recant_mir::eval::{apply, eval};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use recant_opt::gf2::Bits;
use recant_opt::linear::{self, Form};

fn v(i: u32) -> Expr {
    Expr::Val(Value(i))
}
fn lit(k: u32) -> Expr {
    Expr::Lit(k)
}
fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}
fn sh(op: ShiftOp, a: Expr, k: u32) -> Expr {
    Expr::Shift(op, Box::new(a), k)
}

/// Two input words, `%0` and `%1`.
const N: usize = 64;

/// The word of `f` when the inputs are `x`.
fn word(f: &Form, x: &[u32; 2]) -> u32 {
    let mut b = Bits::zero(N);
    b.set_word(0, x[0]);
    b.set_word(1, x[1]);
    (0..32).fold(f.k, |w, r| w ^ u32::from(f.rows[r].dot(&b)) << r)
}

fn samples() -> Vec<[u32; 2]> {
    let mut s: u64 = 7;
    let mut out = vec![[0, 0], [u32::MAX, u32::MAX], [1, 0x8000_0000]];
    for _ in 0..32 {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (s ^ (s >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        out.push([z as u32, (z >> 32) as u32]);
    }
    out
}

/// The reading of `e`, checked against the evaluator where it is taken.
fn read(e: &Expr) -> Option<Form> {
    let f = linear::expr(e, N, &|v: Value| Form::input(N, v.0 as usize))?;
    for x in samples() {
        let want = eval(e, &|v: Value| Some(x[v.0 as usize])).expect("evaluates");
        assert_eq!(word(&f, &x), want, "{e:?} at {x:x?}");
    }
    Some(f)
}

#[test]
fn an_or_that_can_share_a_bit_through_a_constant_is_refused() {
    // bit 0 of the left is the constant 1, of the right bit 0 of %1
    let shared = bin(
        BinOp::Or,
        bin(BinOp::Xor, bin(BinOp::And, v(0), lit(0xffff_fffe)), lit(1)),
        bin(BinOp::And, v(1), lit(1)),
    );
    assert!(read(&shared).is_none());
    // without the constant bit, the two are disjoint: `|` is `^`
    let disjoint = bin(
        BinOp::Or,
        bin(BinOp::And, v(0), lit(0xffff_fffe)),
        bin(BinOp::And, v(1), lit(1)),
    );
    assert!(read(&disjoint).is_some());
    // an `|` with a constant sets its bits
    assert!(read(&bin(BinOp::Or, v(0), lit(0x00f0_000f))).is_some());
}

#[test]
fn shifts_by_32_or_more_give_0() {
    for k in [0, 1, 31, 32, 33, 40, u32::MAX] {
        for op in [ShiftOp::Left, ShiftOp::Right] {
            assert!(read(&sh(op, v(0), k)).is_some(), "{op:?} {k}");
            let f = read(&sh(op, lit(0xdead_beef), k)).expect("a constant");
            assert!(f.is_constant());
        }
    }
}

#[test]
fn rotations_by_constants_are_their_low_five_bits() {
    let h = Form::input(N, 0);
    for k in [0, 1, 31, 32, 33, 64, u32::MAX] {
        for op in [UpdateOp::Rotl, UpdateOp::Rotr] {
            let f = linear::update(op, &h, &Form::constant(N, k)).expect("affine");
            for x in samples() {
                assert_eq!(word(&f, &x), apply(op, x[0], k), "{op:?} {k}");
            }
        }
        // a rotation by a value is not read
        assert!(linear::update(UpdateOp::Rotl, &h, &Form::input(N, 1)).is_none());
    }
}

/// A constant `^=`, then a rotation of the same word (`linear_layer.rc` main):
/// the rotation moves the constant too.
#[test]
fn a_rotation_after_a_constant_xor_rotates_the_constant() {
    let h = Form::input(N, 0);
    for c in [5, 0x8000_0001, 0xdead_beef] {
        let x = linear::update(UpdateOp::Xor, &h, &Form::constant(N, c)).expect("affine");
        for k in [1, 7, 31, 33] {
            for op in [UpdateOp::Rotl, UpdateOp::Rotr] {
                let f = linear::update(op, &x, &Form::constant(N, k)).expect("affine");
                for s in samples() {
                    assert_eq!(
                        word(&f, &s),
                        apply(op, s[0] ^ c, k),
                        "{op:?} {k} after ^ {c:x}"
                    );
                }
            }
        }
    }
}

#[test]
fn operators_on_constants_fold_and_on_values_are_refused() {
    for op in [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Eq, BinOp::Lt] {
        assert!(read(&bin(op, lit(0x8000_0001), lit(3))).is_some_and(|f| f.is_constant()));
        assert!(read(&bin(op, v(0), lit(3))).is_none(), "{op:?}");
    }
    assert!(read(&Expr::Not(Box::new(lit(0)))).is_some_and(|f| f.k == 1));
    assert!(read(&Expr::Not(Box::new(v(0)))).is_none());
    for op in [UpdateOp::Add, UpdateOp::Sub] {
        let h = Form::input(N, 0);
        assert!(linear::update(op, &h, &Form::constant(N, 1)).is_none());
    }
}
