//! PLinOpt `4x4x4` rank-48 dyadic coefficient tables (`accurate` and `sparse`, CeCILL-B 1.0).

use crate::constructions::bilinear;
use crate::linear::Tile;

/// Upstream PLinOpt data commit URL (attributed in `crates/recant-packings/NOTICE`).
pub const PLINOPT_DATA: &str =
    "https://github.com/jgdumas/plinopt/tree/8548506471782d3f68fe7ef3ff8b77c6457d4b49/data";

/// PLinOpt rank-48 factor table identifiers embedded in this module.
pub const FACTORS: [&str; 2] = ["4x4x4_48_accurate-Ginfinf128", "4x4x4_48_sparse-nnz616"];

/// One `48 x 16` plane of signed half-unit coefficients (`value / 2`).
pub type HalfPlane = [[i8; 16]; 48];

/// Triple of `(U, V, W^T)` signed half-unit planes for a `4x4x4` rank-48 scheme.
pub type HalfTerms = [HalfPlane; 3];

/// `4x4x4_48_accurate-Ginfinf128` encoded in signed half-units.
pub const ACCURATE: &str = "\
........-.mp.... pmpmmpmp....-+-+ ....mp..mp......
.....+mm........ mmppppmm--++.... .mp..pm.........
-.pp+.mm-.pp-.pp p...p...-....... ........mm..mm..
+.mp............ ppppmmmm....++++ ..pp..........pp
.+mm.+mm.+mm.-pp ..p...p.......-. .mp..........pm.
-.pp-.pp+.mm-.pp .p...m...-...... ........pp..mm..
.-mp.+pm.-mp.-mp m...p.......-... m..p........m..p
+.pp-.mm-.mm-.mm ...p...m...+.... ..mp..pm........
.-pp.-pp.+mm.-pp .m...p.......-.. .mp..........mp.
+.mp-.pm-.pm-.pm ...m...m...+.... ..........pp..pp
.............-pm pmmppmmp-++-.... .........pp..pp.
.+pm.-mp.-mp.-mp ...p...p.......- m..p........p..m
.+mp.+mp.+mp.-pm ..m...p.......+. .....pp..pp.....
.-pm.-pm.+mp.-pm .p...p.......+.. .....mm..pp.....
.........+mm.... pmpmpmpm-+-+.... .........mp..mp.
-.pm-.pm-.pm+.mp ..p...m...-..... ..........mm..pp
....+.mp........ mmppmmpp....--++ ......pp..mm....
........+.pp.... pmpmpmpm....+-+- ......mp..pm....
.+pp............ pppppppp++++.... p..pp..p........
....-.pp........ mmppppmm....++-- ....pp..pp......
.............+pp mppmpmmp+--+.... ........m..mp..p
.....+pm........ mmppmmpp--++.... m..pm..p........
-.pp............ mmmmmmmm....++++ pp..........mm..
.-mm.+pp.-mm.-mm m...m.......-... ....m..mp..p....
+.pp+.pp+.pp-.mm ..p...p...+..... ..pm..pm........
-.mp-.mp+.pm-.mp .p...p...+...... pm..pm..........
.-mm.+pp.+pp.+pp ...m...p.......+ ....p..pp..p....
.........+pm.... mpmppmpm+-+-.... ........p..mm..p
+.pm-.mp+.pm+.pm m...p...-....... mp..pm..........
............+.pm pmmppmmp....-++- mp..........pm..
............+.pp mppmpmmp....-++- ..pm..........pm
.-pm............ ppppmmmm++++.... .pp..mm.........
..........p..+.p pmmppppp-++-.... ........mppmpppp
....+.m....p.... ppppppmm....++-- ....ppppppmm....
.+pp.-mp.-mp.-mm ...mm..........+ m..pp..pp..pp..m
+.mm-.pp+.pm+.pm .p..m...+....... mp..pm..pp..pp..
.-.m..p......... ppppmppm++++.... pmmppppp........
.+mp.+mm.+mm.-pm ..m..m........+. .mp..mm..mm..pm.
.+pp.-mp.+pm.+pp m......p....-... m..pm..mp..pm..p
+.m............m ppmmmmmm....++++ ppmm........mmmm
.......p+.p..... mppmmpmp....-+-+ ....mpmpmppm....
.-pm.-pp.+mm.-pm .p....m......+.. .mp..pp..mm..mp.
.........+.m..p. pmpmppmm-+-+.... ........ppmmmpmp
...p........-.m. mpmppmmp....-++- mppm........pmpm
+.mp+.mp+.pp-.mm ...m..m...-..... ..pm..pm..mm..pp
..p..-.p........ mmpppmpm--++.... mmppmpmp........
-.pm+.mp+.pp+.pp ..p....m...+.... ..mp..pm..pp..pp
-.pp-.pp+.pm-.mp m....m...-...... pm..pm..mm..pp..
";

/// `4x4x4_48_sparse-nnz616` encoded in signed half-units.
pub const SPARSE: &str = "\
-.-.+.+.-.-..... ....-.+-+.-+.... ....+...........
.......+...+...- .+++.........+++ .......+...+...+
..........+..... -++.....+--.-++. .+...+...-......
.+.-p...m....... +.......-...pm.. .P--++.---.+....
.............++. .....+.......+.. .-++.....+--.+--
...+...-.......+ .......+...-...+ ...+...+.......+
..+.......+...-. --.-....++.+.... .+..............
........-..+.... ....+--.....+--. ..+.......-...-.
.m...++...+..m-. .....+++..mm.... .....+...+--....
....+++......... ..+...........+. ....+.+-+.+-+.+-
...-.......-...+ ....++.+....++.+ ...-.......+...+
.m..-..+.....m.. ......+...-.pm.. ..-.+-........-.
.....++......... ..-.......+...-. .-++.-++.+--....
.-.+............ -.......+...-... --.+--.+++.-....
....p...m.-..... -++.....+.mp-++. .+..-+..--..-...
....-..+........ ......+...-...+. ..+...+.......+.
....m...m....-.+ .-..........pm.. ....++.-++.-P.+-
.+.-.-.+.....+.- .......+...-.... ....++.-........
.m.+...-.....m.+ .......-...+pp.. ...+--.P.......+
.+.-.....+.-.-.+ ....++.+........ ........++.-....
...-...+...-.... +.-+....-.+-+.-+ ...+...+...-....
.p......-..+.m.. ....+--.....pm.. ..-.....+-P...+.
.--..++......--. ...+.......-.... .-++............
.....++..++..--. .....+++........ .........-++....
.p...........p+. .....+....pp.+.. .P--.+...-++..++
+++.---.+++..... ....+.-+........ ........-.-+....
............++.- .+.............. ............-+-.
-m-.+++.-.-..m.. ....+.-+..pm.... ....+...-.-+....
......+...+...-. .....---.+++.... .....+..........
++.-............ -.......+....... -+-.............
....+..-+..--..+ .+++............ ..............-.
.p.-.......-.m.+ ....++.+....pp.. ...+....--.....-
..............+. .....-...+...-.. .+...+.......+..
...-m..+p..-.... +.-+....-.+-pm-. ..+-...-...+....
+p+..........p.. ....+.....mp+... ..-++...+.+-P.+-
........--.+.... ....+--......... ........-+-.....
+++.---.....+++. ...+............ ............-.-+
+++.m--.p....++. ...+......pm.... .-++........+.+-
+.+.....+.+.-.-. ++.+............ ............-...
....p..-p..-...+ .+++........mp+. .......+...+..++
....++.-........ ......+...-..... ....+-+.........
+..--..++..-.... -.+-....+.-+.... ..+.............
........+.+..... +--.........+--. ....+...+...+...
....p++.m....... ..+.......mp..+. .-++--.P-+M.-.-+
+.+............. ....-...+...-... +...+.......+...
+++............. ....+.......+... +.+-....-.-+-.-+
.............+.- .+...........+.. ....--.+--.+--.+
+.+.m...p.+...-. --.-....+.mp.... .-..........-...
";

fn decode_half_unit(c: char) -> i8 {
    match c {
        '.' => 0,
        '+' => 2,
        '-' => -2,
        'p' => 1,
        'm' => -1,
        'P' => 4,
        'M' => -4,
        other => panic!("unexpected half-unit glyph {other:?}"),
    }
}

/// Parse a `48`-row compact half-unit table into `(U, V, W^T)` planes.
#[must_use]
pub fn coefficients(table: &str) -> HalfTerms {
    let mut terms = [[[0i8; 16]; 48]; 3];
    let lines: Vec<&str> = table.trim().lines().collect();
    assert_eq!(lines.len(), 48, "rank-48 table must have 48 rows");
    for (r, line) in lines.into_iter().enumerate() {
        let mut parts = line.split_whitespace();
        for plane in &mut terms {
            let token = parts.next().expect("3 plane columns per row");
            assert_eq!(token.len(), 16, "plane row must have 16 glyphs");
            for (c, ch) in token.chars().enumerate() {
                plane[r][c] = decode_half_unit(ch);
            }
        }
        assert!(parts.next().is_none(), "extra token in rank-48 row");
    }
    terms
}

/// Synthesize a `4 x 4` bilinear `Tile` from signed half-unit planes `(U, V, W^T)`.
#[must_use]
pub fn half_units(terms: &HalfTerms) -> Tile {
    let u_plane = &terms[0];
    let v_plane = &terms[1];
    let mut w_plane = vec![vec![0i8; 48]; 16];
    for (r, row) in terms[2].iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            w_plane[c][r] = val;
        }
    }
    let scale_u: u128 = if u_plane.iter().flatten().any(|&c| c % 2 != 0) {
        2
    } else {
        1
    };
    let scale_v: u128 = if v_plane.iter().flatten().any(|&c| c % 2 != 0) {
        2
    } else {
        1
    };
    let scale_w: u128 = if w_plane.iter().flatten().any(|&c| c % 2 != 0) {
        2
    } else {
        1
    };
    let u_mat: Vec<Vec<i128>> = u_plane
        .iter()
        .map(|row| {
            row.iter()
                .map(|&c| i128::from(c) * scale_u as i128 / 2)
                .collect()
        })
        .collect();
    let v_mat: Vec<Vec<i128>> = v_plane
        .iter()
        .map(|row| {
            row.iter()
                .map(|&c| i128::from(c) * scale_v as i128 / 2)
                .collect()
        })
        .collect();
    let w_mat: Vec<Vec<i128>> = w_plane
        .iter()
        .map(|row| {
            row.iter()
                .map(|&c| i128::from(c) * scale_w as i128 / 2)
                .collect()
        })
        .collect();
    bilinear(4, &u_mat, &v_mat, &w_mat, [scale_u, scale_v, scale_w])
        .expect("valid rank-48 half-unit synthesis")
}
