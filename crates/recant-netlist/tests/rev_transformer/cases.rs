use std::path::PathBuf;

pub(super) struct Kernel {
    pub name: &'static str,
    pub path: PathBuf,
    pub inputs: Vec<Vec<u32>>,
    pub reference: fn(&[u32]) -> Vec<u32>,
}

fn kernel(name: &'static str, words: usize, reference: fn(&[u32]) -> Vec<u32>) -> Kernel {
    Kernel {
        name,
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../recant-netlist/kernels/transformer")
            .join(format!("{name}.rc")),
        inputs: vectors(words),
        reference,
    }
}

pub(super) fn kernels() -> [Kernel; 5] {
    [
        kernel("lifting_rotary_mixer", 2, |x| {
            vec![x[1].wrapping_neg(), x[0]]
        }),
        kernel("bitlinear_ternary_schoolbook", 5, |x| {
            vec![
                x[0],
                x[1],
                x[2],
                x[3].wrapping_add(x[0]).wrapping_sub(x[2]),
                x[4].wrapping_add(x[1]).wrapping_sub(x[0]),
            ]
        }),
        kernel("branchless_relu_clamp", 3, |x| {
            vec![
                x[0],
                x[1].wrapping_add(relu(x[0])),
                x[2].wrapping_add(clamp(x[0])),
            ]
        }),
        kernel("revnet_coupling_block", 5, couple),
        kernel("rev_transformer_microblock", 5, |x| {
            couple(&[x[0], x[1], x[3].wrapping_neg(), x[2], x[4]])
        }),
    ]
}

fn vectors(n: usize) -> Vec<Vec<u32>> {
    let edge = [
        0,
        1,
        126,
        127,
        128,
        129,
        0x7fff,
        0x8000,
        0xff7f,
        0xff80,
        0xff81,
        0xffff,
        0x7fff_ffff,
        0x8000_0000,
        u32::MAX,
    ];
    let mut rows = vec![];
    for a in edge {
        for b in edge {
            rows.push((0..n).map(|i| if i % 2 == 0 { a } else { b }).collect());
        }
    }
    let mut state = 0x158_2027u32;
    for _ in 0..512 {
        rows.push(
            (0..n)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state
                })
                .collect(),
        );
    }
    rows
}

fn relu(x: u32) -> u32 {
    (x as i16).max(0) as u32
}

fn clamp(x: u32) -> u32 {
    (x as i16).clamp(-128, 127) as u32
}

fn couple(x: &[u32]) -> Vec<u32> {
    let a = x[0].wrapping_add(x[2]).wrapping_sub(x[4]);
    let b = x[1].wrapping_add(x[3]).wrapping_sub(x[2]);
    vec![
        a,
        b,
        x[2].wrapping_add(clamp(a)),
        x[3].wrapping_add(relu(b)),
        x[4],
    ]
}
