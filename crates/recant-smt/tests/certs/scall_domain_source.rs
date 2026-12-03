#![no_std]
#[inline(never)]
pub fn pure(x: u8) -> u32 {
    u32::from(x).wrapping_mul(3)
}
#[inline(never)]
pub fn guarded(x: u8, limit: u32) -> u32 {
    let y = pure(x);
    assert!(y >= limit, "limit");
    y
}
pub fn entry(x: u8, limit: u32) -> u32 {
    guarded(x, limit).wrapping_add(1)
}
