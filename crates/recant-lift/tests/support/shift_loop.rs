//! A loop lifted in place with a shift by a value inside it, and one
//! before it (#367), as rustc writes `ops_loop`'s kind of loop (opt-level
//! 1): the shift before the loop is stepped, its `2^n` word live at the
//! loop's top; the one inside is the sum over every amount, the loop's
//! pure value, as before #367. [`native`] is the function it reads.

/// The fixture's IR.
pub const SHIFT_LOOP: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @shift_loop(i32 noundef %0, i32 noundef %1, i32 noundef %n) unnamed_addr {
start:
  %k0 = and i32 %n, 31
  %p = lshr i32 %0, %k0
  br label %bb1

bb1:
  %i = phi i32 [ 0, %start ], [ %i1, %bb1 ]
  %b = phi i32 [ %1, %start ], [ %b1, %bb1 ]
  %a = phi i32 [ %p, %start ], [ %a1, %bb1 ]
  %k = and i32 %b, 31
  %s = lshr i32 %b, %k
  %a1 = add i32 %a, %s
  %b1 = xor i32 %b, -1640531527
  %i1 = add nuw i32 %i, 1
  %c1 = icmp ult i32 %a1, %b1
  %c2 = icmp ult i32 %i1, %n
  %c = and i1 %c2, %c1
  br i1 %c, label %bb1, label %bb9

bb9:
  %r = xor i32 %a1, %b1
  %r1 = xor i32 %r, %i1
  ret i32 %r1
}
"#;

/// The function the fixture reads.
pub fn native(a0: u32, b0: u32, n: u32) -> u32 {
    let (mut a, mut b, mut i) = (a0 >> (n & 31), b0, 0u32);
    loop {
        a = a.wrapping_add(b >> (b & 31));
        b ^= 0x9e37_79b9;
        i = i.wrapping_add(1);
        if a < b && i < n {
            continue;
        }
        return a ^ b ^ i;
    }
}
