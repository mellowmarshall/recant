//! Real `no_std`-compatible Rust kernels compiled with `rustc --emit=llvm-ir`
//! for end-to-end lifting and native parity testing of local `alloca` arrays,
//! call-with-arrays, input-bounded loops, and bounded self-recursive call
//! trees (#507, #483, #462).

#[inline(never)]
pub fn local_dyn_u32(a: u32, b: u32, wi: u32, ri: u32) -> u32 {
    let mut buf = [a, b, a ^ b, a.wrapping_add(b)];
    let w = (wi & 3) as usize;
    buf[w] = buf[w].wrapping_add(0x9e37);
    buf[(ri & 3) as usize]
}

#[inline(never)]
pub fn local_dyn_u16(a: u16, b: u16, wi: u32, ri: u32) -> u16 {
    let mut buf = [a, b, a ^ b, a.wrapping_add(b)];
    let w = (wi & 3) as usize;
    buf[w] = buf[w].wrapping_add(0x1234);
    buf[(ri & 3) as usize]
}

#[inline(never)]
pub fn local_dyn_u8(a: u8, b: u8, wi: u32, ri: u32) -> u8 {
    let mut buf = [
        a,
        b,
        a ^ b,
        a.wrapping_add(b),
        b.wrapping_add(1),
        a.wrapping_add(3),
        a ^ 0x5a,
        b ^ 0xa5,
    ];
    let w = (wi & 7) as usize;
    buf[w] = buf[w].wrapping_add(0x37);
    buf[(ri & 7) as usize]
}

#[inline(never)]
pub fn local_loop_u32(a: u32, n: u32, ri: u32) -> u32 {
    let mut buf = [0u32; 8];
    let lim = n.min(8);
    let mut i = 0u32;
    while i < lim {
        buf[i as usize] = a.wrapping_add(i.wrapping_mul(3)).rotate_left(1);
        i = i.wrapping_add(1);
    }
    buf[(ri & 7) as usize]
}

#[inline(never)]
fn fill_and_mix(buf: &mut [u32; 4], k: u32) {
    buf[0] = buf[0].wrapping_add(k);
    buf[1] ^= buf[0];
    buf[2] = buf[2].wrapping_add(buf[1]);
    buf[3] ^= buf[2].rotate_left(7);
}

#[inline(never)]
fn sum_arr(buf: &[u32; 4]) -> u32 {
    buf[0]
        .wrapping_add(buf[1])
        .wrapping_add(buf[2])
        .wrapping_add(buf[3])
}

#[inline(never)]
fn mix_two(dst: &mut [u32; 4], src: &[u32; 4], k: u32) {
    dst[0] = dst[0].wrapping_add(src[0] ^ k);
    dst[1] = dst[1].wrapping_add(src[1] ^ k);
    dst[2] = dst[2].wrapping_add(src[2] ^ k);
    dst[3] = dst[3].wrapping_add(src[3] ^ k);
}

#[inline(never)]
pub fn local_call_arr(a: u32, b: u32, k: u32) -> u32 {
    let mut buf = [a, b, a ^ 1, b ^ 2];
    fill_and_mix(&mut buf, k);
    sum_arr(&buf)
}

#[inline(never)]
pub fn local_call_two(a: u32, b: u32, k: u32) -> u32 {
    let src = [a, b, a.wrapping_add(1), b.wrapping_add(2)];
    let mut dst = [b, a, a ^ b, k];
    mix_two(&mut dst, &src, k);
    sum_arr(&dst)
}

#[inline(never)]
pub fn param_call_arr(buf: &mut [u32; 4], k: u32) -> u32 {
    fill_and_mix(buf, k);
    sum_arr(buf)
}

#[inline(never)]
pub fn bounded_u_loop(mut a: u32, b: u32, n: u32) -> u32 {
    let lim = n.min(16);
    let mut i = 0u32;
    while i < lim {
        a = a.wrapping_add(b) ^ i;
        a = a.rotate_left(3);
        i = i.wrapping_add(1);
    }
    a
}

#[inline(never)]
pub fn bounded_s_loop(mut a: u32, b: i32, n: i32) -> u32 {
    let lim = n.clamp(0, 12);
    let mut i = 0i32;
    while i < lim {
        a = a.wrapping_add((i ^ b) as u32);
        i = i.wrapping_add(1);
    }
    a
}

#[inline(never)]
fn rec_tri_inner(n: u32) -> u32 {
    if n == 0 {
        0
    } else {
        n.wrapping_add(rec_tri_inner(n - 1))
    }
}

#[inline(never)]
pub fn rec_tri_driver(n: u32) -> u32 {
    rec_tri_inner(n & 15)
}

#[inline(never)]
pub fn rec_linear(n: u32, x: u32) -> u32 {
    if n > 8 {
        return 0;
    }
    if n == 0 {
        return x;
    }
    let sub = rec_linear(n.wrapping_sub(1), x.wrapping_add(n));
    sub.rotate_left(3) ^ n
}

#[inline(never)]
pub fn rec_tree(n: u32, x: u32) -> u32 {
    if n > 4 {
        return 0;
    }
    if n == 0 {
        return x ^ 0x5a5a;
    }
    let l = rec_tree(n.wrapping_sub(1), x.wrapping_add(1));
    let r = rec_tree(n.wrapping_sub(1), x ^ n);
    l.rotate_left(1).wrapping_add(r) ^ x
}

#[inline(never)]
pub fn rec_fib(n: u32) -> u32 {
    if n > 8 {
        return 0;
    }
    if n < 2 {
        return n;
    }
    rec_fib(n.wrapping_sub(1)).wrapping_add(rec_fib(n.wrapping_sub(2)))
}

#[inline(never)]
pub fn rec_halve(n: u32, acc: u32) -> u32 {
    if n > 255 {
        return 0;
    }
    if n == 0 {
        return acc;
    }
    let sub = rec_halve(n >> 1, acc ^ n);
    sub.rotate_left(1).wrapping_add(1)
}

#[allow(dead_code)]
#[inline(never)]
pub fn mut_a(n: u32, x: u32) -> u32 {
    if n > 4 {
        return 0;
    }
    if n == 0 {
        return x;
    }
    mut_b(n.wrapping_sub(1), x.wrapping_add(1)) ^ n
}

#[allow(dead_code)]
#[inline(never)]
pub fn mut_b(n: u32, x: u32) -> u32 {
    if n > 4 {
        return 0;
    }
    if n == 0 {
        return x ^ 3;
    }
    mut_a(n.wrapping_sub(1), x.wrapping_add(2)).wrapping_add(n)
}
