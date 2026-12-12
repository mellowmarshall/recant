//! SHA-256 (FIPS 180-4): the keys and the checksums of the certificate
//! cache ([`crate::cert_cache`]). The crate has no hash dependency, and
//! the cache must not spawn a process per query.

/// The round constants.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The initial hash value.
const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

macro_rules! ror {
    ($x:expr, $n:expr) => {{
        let x: u32 = $x;
        const N: u32 = $n;
        (x >> N) | (x << (32 - N))
    }};
}

macro_rules! round {
    ($a:ident, $b:ident, $c:ident, $d:ident, $e:ident, $f:ident, $g:ident, $h:ident, $k:expr, $w:expr) => {{
        let s1 = ror!(ror!(ror!($e, 14) ^ $e, 5) ^ $e, 6);
        let ch = $g ^ ($e & ($f ^ $g));
        let t1 = $h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add($k)
            .wrapping_add($w);
        let s0 = ror!(ror!(ror!($a, 9) ^ $a, 11) ^ $a, 2);
        let maj = ($a & ($b | $c)) | ($b & $c);
        $d = $d.wrapping_add(t1);
        $h = t1.wrapping_add(s0).wrapping_add(maj);
    }};
}

macro_rules! sched_calc {
    ($w:ident, $i:expr) => {{
        const I0: usize = $i;
        const I1: usize = (I0 + 1) & 15;
        const I9: usize = (I0 + 9) & 15;
        const I14: usize = (I0 + 14) & 15;
        let x0 = $w[I1];
        let x1 = $w[I14];
        let s0 = ror!(ror!(x0, 11) ^ x0, 7) ^ (x0 >> 3);
        let s1 = ror!(ror!(x1, 2) ^ x1, 17) ^ (x1 >> 10);
        $w[I0]
            .wrapping_add($w[I9])
            .wrapping_add(s0)
            .wrapping_add(s1)
    }};
}

macro_rules! sched {
    ($w:ident, $i:expr) => {{
        const I0: usize = $i;
        let word = sched_calc!($w, $i);
        $w[I0] = word;
        word
    }};
}

macro_rules! rounds16_sched {
    ($w:ident, $a:ident, $b:ident, $c:ident, $d:ident, $e:ident, $f:ident, $g:ident, $h:ident, $base:expr, $final:tt) => {{
        const BASE: usize = $base;
        let w0 = sched!($w, 0);
        round!($a, $b, $c, $d, $e, $f, $g, $h, const { K[BASE] }, w0);
        let w1 = sched!($w, 1);
        round!($h, $a, $b, $c, $d, $e, $f, $g, const { K[BASE + 1] }, w1);
        let w2 = sched!($w, 2);
        round!($g, $h, $a, $b, $c, $d, $e, $f, const { K[BASE + 2] }, w2);
        let w3 = sched!($w, 3);
        round!($f, $g, $h, $a, $b, $c, $d, $e, const { K[BASE + 3] }, w3);
        let w4 = sched!($w, 4);
        round!($e, $f, $g, $h, $a, $b, $c, $d, const { K[BASE + 4] }, w4);
        let w5 = sched!($w, 5);
        round!($d, $e, $f, $g, $h, $a, $b, $c, const { K[BASE + 5] }, w5);
        let w6 = sched!($w, 6);
        round!($c, $d, $e, $f, $g, $h, $a, $b, const { K[BASE + 6] }, w6);
        let w7 = sched!($w, 7);
        round!($b, $c, $d, $e, $f, $g, $h, $a, const { K[BASE + 7] }, w7);
        let w8 = sched!($w, 8);
        round!($a, $b, $c, $d, $e, $f, $g, $h, const { K[BASE + 8] }, w8);
        let w9 = sched!($w, 9);
        round!($h, $a, $b, $c, $d, $e, $f, $g, const { K[BASE + 9] }, w9);
        let w10 = sched!($w, 10);
        round!($g, $h, $a, $b, $c, $d, $e, $f, const { K[BASE + 10] }, w10);
        let w11 = sched!($w, 11);
        round!($f, $g, $h, $a, $b, $c, $d, $e, const { K[BASE + 11] }, w11);
        let w12 = sched!($w, 12);
        round!($e, $f, $g, $h, $a, $b, $c, $d, const { K[BASE + 12] }, w12);
        let w13 = sched!($w, 13);
        round!($d, $e, $f, $g, $h, $a, $b, $c, const { K[BASE + 13] }, w13);
        let w14 = $final!($w, 14);
        round!($c, $d, $e, $f, $g, $h, $a, $b, const { K[BASE + 14] }, w14);
        let w15 = $final!($w, 15);
        round!($b, $c, $d, $e, $f, $g, $h, $a, const { K[BASE + 15] }, w15);
    }};
}

/// One 64-byte block into the state `h`.
#[allow(clippy::manual_rotate)]
fn block(h: &mut [u32; 8], src: &[u8; 64]) {
    let mut w = [
        u32::from_be_bytes([src[0], src[1], src[2], src[3]]),
        u32::from_be_bytes([src[4], src[5], src[6], src[7]]),
        u32::from_be_bytes([src[8], src[9], src[10], src[11]]),
        u32::from_be_bytes([src[12], src[13], src[14], src[15]]),
        u32::from_be_bytes([src[16], src[17], src[18], src[19]]),
        u32::from_be_bytes([src[20], src[21], src[22], src[23]]),
        u32::from_be_bytes([src[24], src[25], src[26], src[27]]),
        u32::from_be_bytes([src[28], src[29], src[30], src[31]]),
        u32::from_be_bytes([src[32], src[33], src[34], src[35]]),
        u32::from_be_bytes([src[36], src[37], src[38], src[39]]),
        u32::from_be_bytes([src[40], src[41], src[42], src[43]]),
        u32::from_be_bytes([src[44], src[45], src[46], src[47]]),
        u32::from_be_bytes([src[48], src[49], src[50], src[51]]),
        u32::from_be_bytes([src[52], src[53], src[54], src[55]]),
        u32::from_be_bytes([src[56], src[57], src[58], src[59]]),
        u32::from_be_bytes([src[60], src[61], src[62], src[63]]),
    ];
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);

    round!(a, b, c, d, e, f, g, hh, const { K[0] }, w[0]);
    round!(hh, a, b, c, d, e, f, g, const { K[1] }, w[1]);
    round!(g, hh, a, b, c, d, e, f, const { K[2] }, w[2]);
    round!(f, g, hh, a, b, c, d, e, const { K[3] }, w[3]);
    round!(e, f, g, hh, a, b, c, d, const { K[4] }, w[4]);
    round!(d, e, f, g, hh, a, b, c, const { K[5] }, w[5]);
    round!(c, d, e, f, g, hh, a, b, const { K[6] }, w[6]);
    round!(b, c, d, e, f, g, hh, a, const { K[7] }, w[7]);
    round!(a, b, c, d, e, f, g, hh, const { K[8] }, w[8]);
    round!(hh, a, b, c, d, e, f, g, const { K[9] }, w[9]);
    round!(g, hh, a, b, c, d, e, f, const { K[10] }, w[10]);
    round!(f, g, hh, a, b, c, d, e, const { K[11] }, w[11]);
    round!(e, f, g, hh, a, b, c, d, const { K[12] }, w[12]);
    round!(d, e, f, g, hh, a, b, c, const { K[13] }, w[13]);
    round!(c, d, e, f, g, hh, a, b, const { K[14] }, w[14]);
    round!(b, c, d, e, f, g, hh, a, const { K[15] }, w[15]);

    rounds16_sched!(w, a, b, c, d, e, f, g, hh, 16, sched);
    rounds16_sched!(w, a, b, c, d, e, f, g, hh, 32, sched);
    rounds16_sched!(w, a, b, c, d, e, f, g, hh, 48, sched_calc);

    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

/// Incremental SHA-256 hasher (FIPS 180-4) so callers can hash multiple
/// slices without concatenating them into a temporary buffer.
pub struct Hasher {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    /// Start a new SHA-256 digest.
    pub fn new() -> Self {
        Self {
            h: H0,
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    /// Absorb `data` into the digest.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self
            .total_len
            .checked_add(u64::try_from(data.len()).expect("a length fits in 64 bits"))
            .expect("a length fits in 64 bits");
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                block(&mut self.h, &self.buf);
                self.buf_len = 0;
            }
        }
        let (whole, rest) = data.as_chunks::<64>();
        for b in whole {
            block(&mut self.h, b);
        }
        if !rest.is_empty() {
            self.buf[..rest.len()].copy_from_slice(rest);
            self.buf_len = rest.len();
        }
    }

    /// Finalize and format the digest in lowercase hex.
    pub fn finish_hex(mut self) -> String {
        let bits = self
            .total_len
            .checked_mul(8)
            .expect("a length in bits fits in 64 bits");
        let mut tail = [0u8; 128];
        tail[..self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
        tail[self.buf_len] = 0x80;
        let pad_len = if self.buf_len < 56 { 64 } else { 128 };
        tail[pad_len - 8..pad_len].copy_from_slice(&bits.to_be_bytes());
        for b in tail[..pad_len].as_chunks::<64>().0 {
            block(&mut self.h, b);
        }
        let mut out = String::with_capacity(64);
        for x in self.h {
            use std::fmt::Write;
            let _ = write!(&mut out, "{x:08x}");
        }
        out
    }
}

/// The SHA-256 of `data`, in lowercase hex.
pub fn hex(data: &[u8]) -> String {
    let mut hasher = Hasher::new();
    hasher.update(data);
    hasher.finish_hex()
}

#[cfg(test)]
mod tests {
    use super::{Hasher, hex};

    #[test]
    fn fips_180_4_and_padding_boundary_vectors() {
        let cases: &[(&[u8], &str)] = &[
            (
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                &[b'a'; 55],
                "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                &[b'a'; 63],
                "7d3e74a05d7db15bce4ad9ec0658ea98e3f06eeecf16b4c6fff2da457ddc2f34",
            ),
            (
                &[b'a'; 64],
                "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
            ),
            (
                &[b'a'; 65],
                "635361c48bb9eab14198e76ea8ab7f1a41685d6ad62aa9146d301d4f17eb0ae0",
            ),
            (
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmno\
                  ijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
            (
                &[b'a'; 119],
                "31eba51c313a5c08226adf18d4a359cfdfd8d2e816b13f4af952f7ea6584dcfb",
            ),
            (
                &[b'a'; 120],
                "2f3d335432c70b580af0e8e1b3674a7c020d683aa5f73aaaedfdc55af904c21c",
            ),
            (
                &[b'a'; 127],
                "c57e9278af78fa3cab38667bef4ce29d783787a2f731d4e12200270f0c32320a",
            ),
            (
                &[b'a'; 128],
                "6836cf13bac400e9105071cd6af47084dfacad4e5e302c94bfed24e013afb73e",
            ),
            (
                &[b'a'; 129],
                "c12cb024a2e5551cca0e08fce8f1c5e314555cc3fef6329ee994a3db752166ae",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(hex(input), *want, "len={}", input.len());
        }
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(&million),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn multi_chunk_update_matches_single_shot_hex() {
        let data: Vec<u8> = (0..1024usize)
            .map(|i| ((i.wrapping_mul(131).wrapping_add(17)) & 0xff) as u8)
            .collect();
        for len in [0, 1, 55, 56, 63, 64, 65, 119, 120, 127, 128, 129, 257, 1024] {
            let slice = &data[..len];
            let expected = hex(slice);
            for chunk_size in [1, 3, 7, 63, 64, 65] {
                let mut h = Hasher::new();
                for chunk in slice.chunks(chunk_size) {
                    h.update(chunk);
                }
                assert_eq!(h.finish_hex(), expected, "len={len} chunk={chunk_size}");
            }
            let mut h = Hasher::default();
            let mut pos = 0;
            let mut step = 1usize;
            while pos < slice.len() {
                let end = (pos + step).min(slice.len());
                h.update(&slice[pos..end]);
                pos = end;
                step = (step * 5 + 3) % 73 + 1;
            }
            assert_eq!(h.finish_hex(), expected, "len={len} irregular");
        }
    }
}
