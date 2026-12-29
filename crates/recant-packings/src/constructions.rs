//! Base bilinear matrix-multiplication constructions (`schoolbook`, `Strassen`, `Winograd`, `polynomial`).

use crate::PackingError;
use crate::linear::{Tile, compose, synthesize};

/// Build an `n x n` bilinear tile by synthesizing linear programs for `(u, v, w)` with power-of-two `scales`.
pub fn bilinear(
    n: usize,
    u: &[Vec<i128>],
    v: &[Vec<i128>],
    w: &[Vec<i128>],
    scales: [u128; 3],
) -> Result<Tile, String> {
    Ok(Tile {
        n,
        u: synthesize(u, scales[0])?,
        v: synthesize(v, scales[1])?,
        w: synthesize(w, scales[2])?,
    })
}

/// Standard `n x n` schoolbook matrix multiplication (`rank = n^3`).
#[must_use]
pub fn schoolbook(n: usize) -> Tile {
    let m = n * n;
    let mut u = Vec::with_capacity(n * n * n);
    let mut v = Vec::with_capacity(n * n * n);
    let mut w = vec![vec![0i128; n * n * n]; m];
    let mut term = 0usize;
    for i in 0..n {
        for j in 0..n {
            for k in 0..n {
                let mut ur = vec![0i128; m];
                ur[i * n + j] = 1;
                u.push(ur);
                let mut vr = vec![0i128; m];
                vr[j * n + k] = 1;
                v.push(vr);
                w[i * n + k][term] = 1;
                term += 1;
            }
        }
    }
    bilinear(n, &u, &v, &w, [1, 1, 1]).expect("valid schoolbook construction")
}

/// Parse compact `+. -` sign-matrix rows into integer matrices.
#[must_use]
pub fn signs(rows: &[&str]) -> Vec<Vec<i128>> {
    rows.iter()
        .map(|row| {
            row.chars()
                .map(|c| match c {
                    '+' => 1,
                    '-' => -1,
                    '.' => 0,
                    other => panic!("unexpected sign character {other:?}"),
                })
                .collect()
        })
        .collect()
}

/// Classical `2 x 2` Strassen algorithm (`rank = 7`).
#[must_use]
pub fn strassen() -> Tile {
    let u = signs(&["+..+", "..++", "+...", "...+", "++..", "-.+.", ".+.-"]);
    let v = signs(&["+..+", "+...", ".+.-", "-.+.", "...+", "++..", "..++"]);
    let w = signs(&["+..+-.+", "..+.+..", ".+.+...", "+-+..+."]);
    bilinear(2, &u, &v, &w, [1, 1, 1]).expect("valid Strassen construction")
}

/// `2 x 2` Winograd variant of Strassen (`rank = 7`, fewer additions).
#[must_use]
pub fn winograd() -> Tile {
    let u = signs(&["+...", ".+..", "++--", "...+", "..++", "-.++", "+.-."]);
    let v = signs(&["+...", "..+.", "...+", "+--+", "-+..", "+-.+", ".-.+"]);
    let w = signs(&["++.....", "+.+.++.", "+..-.++", "+...+++"]);
    bilinear(2, &u, &v, &w, [1, 1, 1]).expect("valid Winograd construction")
}

/// `2 x 2` polynomial packing evaluating `(A0 + x A1)(B0 + x B1)` at `x = ±1` (`rank = 8`, `w` denominator `2`).
#[must_use]
pub fn polynomial() -> Tile {
    let mut u = Vec::with_capacity(8);
    let mut v = Vec::with_capacity(8);
    let mut w = vec![vec![0i128; 8]; 4];
    let mut term = 0usize;
    for i in 0..2 {
        for j in 0..2 {
            for x in [-1i128, 1i128] {
                let mut ur = Vec::with_capacity(4);
                for row in 0..2 {
                    for k in 0..2u32 {
                        ur.push(if row == i { x.pow(k) } else { 0 });
                    }
                }
                let mut vr = Vec::with_capacity(4);
                for k in 0..2u32 {
                    for col in 0..2 {
                        vr.push(if col == j { x.pow(k) } else { 0 });
                    }
                }
                u.push(ur);
                v.push(vr);
                w[2 * i + j][term] = 1;
                term += 1;
            }
        }
    }
    bilinear(2, &u, &v, &w, [1, 1, 2]).expect("valid polynomial construction")
}

/// Recursive `levels`-fold composition of `tile` with itself (`levels >= 1`).
pub fn power(tile: &Tile, levels: usize) -> Result<Tile, PackingError> {
    tile.validate()?;
    (1..levels).try_fold(tile.clone(), |result, _| compose(tile, &result))
}
