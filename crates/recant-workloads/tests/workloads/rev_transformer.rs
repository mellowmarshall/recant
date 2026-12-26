use recant_workloads::qgemm::Lcg;
use recant_workloads::rev_transformer::{Config, Error, RevTransformer};

const SMALL: Config = Config {
    seq_len: 2,
    d_model: 4,
    num_heads: 2,
    ffn_dim: 3,
    num_layers: 2,
};

#[test]
fn golden_attention_and_modular_inverse() {
    let net = RevTransformer::seeded(SMALL, 42).unwrap();
    let src = [127, -128, 3, 1, -128, 127, 5, -12];
    assert_eq!(
        net.attention(0, &src).unwrap(),
        [84, 3, -9, -77, -86, -4, 10, 80]
    );
    let mut dst = [127; 8];
    net.attention_forward(0, &src, &mut dst).unwrap();
    assert_eq!(dst, [-45, -126, 118, 50, 41, 123, -119, -49]);
    net.attention_inverse(0, &src, &mut dst).unwrap();
    assert_eq!(dst, [127; 8]);
}

#[test]
fn golden_two_layer_stack() {
    let net = RevTransformer::seeded(SMALL, 42).unwrap();
    let x = [
        127, -128, 3, 2, 127, -128, 3, 1, 4, 1, -128, 127, -128, 127, 5, -12,
    ];
    let mut y = x;
    net.forward(&mut y).unwrap();
    assert_eq!(
        y,
        [
            126, 127, 11, 3, 127, -128, 3, 1, -11, 0, -118, -115, 120, -124, 0, -13
        ]
    );
    net.inverse(&mut y).unwrap();
    assert_eq!(y, x);
}

#[test]
fn inverse_recovers_boundary_across_seeds_and_depths() {
    for num_layers in [1, 2, 4, 12, 32] {
        for (d_model, num_heads) in [(1, 1), (6, 2), (8, 4), (12, 3)] {
            let cfg = Config {
                seq_len: 5,
                d_model,
                num_heads,
                ffn_dim: 17,
                num_layers,
            };
            for seed in [0, 1, 42, 98765, u32::MAX] {
                let mut rng = Lcg(seed);
                let x: Vec<_> = (0..2 * cfg.seq_len * d_model)
                    .map(|_| rng.next_i8())
                    .collect();
                let mut y = x.clone();
                RevTransformer::seeded(cfg, seed)
                    .unwrap()
                    .forward(&mut y)
                    .unwrap();
                RevTransformer::seeded(cfg, seed)
                    .unwrap()
                    .inverse(&mut y)
                    .unwrap();
                assert_eq!(y, x, "{cfg:?}, seed {seed}");
            }
        }
    }
}

#[test]
fn activation_memory_counts_live_tensors() {
    let one = Config {
        num_layers: 1,
        ..SMALL
    }
    .activation_memory()
    .unwrap();
    assert_eq!(one.boundary_bytes, 16);
    assert_eq!(one.saved_per_layer_bytes, 16 + 16 + 24 + 8 + 8 + 6);
    assert_eq!(one.workspace_bytes, 4 * 8 + 4 * 2);
    assert_eq!(one.standard_bytes, 94);
    assert_eq!(one.reversible_bytes, 56);
    assert_eq!(one.crossover_layers, 1);
    assert_eq!(one.reduction_factor, 94.0 / 56.0);
    for num_layers in [2, 8, 64, 512] {
        let report = Config {
            num_layers,
            ..SMALL
        }
        .activation_memory()
        .unwrap();
        assert_eq!(report.standard_bytes, 16 + num_layers * 78);
        assert_eq!(report.reversible_bytes, one.reversible_bytes);
        assert_eq!(
            report.reduction_factor,
            (16 + num_layers * 78) as f64 / 56.0
        );
    }
    let wide = Config {
        ffn_dim: 64,
        ..SMALL
    }
    .activation_memory()
    .unwrap();
    assert_eq!(wide.workspace_bytes, 8 + 128);
    let heads = Config {
        num_heads: 4,
        ..SMALL
    }
    .activation_memory()
    .unwrap();
    assert_eq!(heads.saved_per_layer_bytes, 86);
    assert_eq!(heads.workspace_bytes, 40);
}

#[test]
fn reject_invalid_shapes_and_size_overflow() {
    for cfg in [
        Config {
            seq_len: 0,
            ..SMALL
        },
        Config {
            num_heads: 0,
            ..SMALL
        },
        Config {
            num_heads: 3,
            ..SMALL
        },
        Config {
            num_layers: 0,
            ..SMALL
        },
        Config {
            ffn_dim: 0,
            ..SMALL
        },
        Config {
            d_model: 0,
            ..SMALL
        },
    ] {
        assert_eq!(cfg.activation_memory(), Err(Error::Shape));
        assert!(matches!(RevTransformer::seeded(cfg, 0), Err(Error::Shape)));
    }
    for cfg in [
        Config {
            seq_len: usize::MAX,
            ..SMALL
        },
        Config {
            num_layers: usize::MAX,
            ..SMALL
        },
        Config {
            ffn_dim: usize::MAX,
            ..SMALL
        },
    ] {
        assert_eq!(cfg.activation_memory(), Err(Error::Size));
        assert!(matches!(RevTransformer::seeded(cfg, 0), Err(Error::Size)));
    }
    let net = RevTransformer::seeded(SMALL, 42).unwrap();
    assert_eq!(net.forward(&mut [0; 15]), Err(Error::Shape));
    assert_eq!(net.inverse(&mut [0; 17]), Err(Error::Shape));
    assert_eq!(net.attention(2, &[0; 8]), Err(Error::Shape));
    assert_eq!(
        net.attention_forward(0, &[0; 8], &mut [0; 9]),
        Err(Error::Shape)
    );
}
