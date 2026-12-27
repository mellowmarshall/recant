use recant_workloads::fft::{self, Cq15};
use recant_workloads::qgemm::Lcg;
use recant_workloads::rev_transformer::{Config, RevTransformer};
use recant_workloads::spatial_pipelines::stream::{BoundedStream, run_kahn};
use recant_workloads::spatial_pipelines::{
    ChannelStats, Policy, Schedule, SpatialPipelineError as Error, Stats, chacha20_arx,
    chacha20_arx_inverse, fft8_q15, fir_q15, haar_lift, haar_lift_inverse, rev_transformer,
    rev_transformer_inverse, verify,
};
use recant_workloads::{chacha20, fir, wavelet};

#[test]
fn moves_clear_sources_and_reject_dirty_targets_even_for_zero_payloads() {
    assert_eq!(
        BoundedStream::<u32>::new(0).unwrap_err(),
        Error::ZeroCapacity
    );
    assert_eq!(
        BoundedStream::<u32>::new(usize::MAX).unwrap_err(),
        Error::Size
    );
    let mut fifo = BoundedStream::new(1).unwrap();
    let mut zero = 0;
    assert_eq!(fifo.recv(&mut zero), Err(Error::Empty));
    assert_eq!(fifo.unsend(&mut zero), Err(Error::Empty));
    fifo.send(&mut zero).unwrap();
    assert_eq!(fifo.len(), 1);
    assert_eq!(fifo.verify_zero(), Err(Error::Residual));
    let mut live = 91;
    assert_eq!(fifo.recv(&mut live), Err(Error::NonZeroTarget));
    assert_eq!(fifo.unsend(&mut live), Err(Error::NonZeroTarget));
    assert_eq!(fifo.send(&mut live), Err(Error::Full));
    assert_eq!(fifo.unrecv(&mut live), Err(Error::Full));
    assert_eq!(live, 91);
    fifo.recv(&mut zero).unwrap();
    assert_eq!(zero, 0);
    fifo.unrecv(&mut live).unwrap();
    assert_eq!(live, 0);
    fifo.unsend(&mut live).unwrap();
    assert_eq!(live, 91);
    fifo.verify_zero().unwrap();
    assert_eq!(
        fifo.stats(),
        ChannelStats {
            transfers: 2,
            occupancy: 0,
            peak_occupancy: 1,
            max_burst: 1,
            stalls: 4,
        }
    );
}

#[test]
fn undo_across_a_wrapped_ring_recovers_each_register_in_reverse_order() {
    let mut q = BoundedStream::new(3).unwrap();
    let mut src = [10, 20, 30, 40];
    let mut dst = [0; 2];
    q.send(&mut src[0]).unwrap();
    q.send(&mut src[1]).unwrap();
    q.recv(&mut dst[0]).unwrap();
    q.send(&mut src[2]).unwrap();
    q.send(&mut src[3]).unwrap();
    q.recv(&mut dst[1]).unwrap();
    assert_eq!(src, [0; 4]);
    assert_eq!(dst, [10, 20]);
    assert_eq!(q.stats().peak_occupancy, 3);
    assert_eq!(q.stats().max_burst, 2);
    q.unrecv(&mut dst[1]).unwrap();
    q.unsend(&mut src[3]).unwrap();
    q.unsend(&mut src[2]).unwrap();
    q.unrecv(&mut dst[0]).unwrap();
    q.unsend(&mut src[1]).unwrap();
    q.unsend(&mut src[0]).unwrap();
    assert_eq!(src, [10, 20, 30, 40]);
    assert_eq!(dst, [0, 0]);
    assert_eq!(q.stats().transfers, 6);
    q.verify_zero().unwrap();
}

#[test]
fn each_policy_has_a_distinct_ready_order_and_fails_a_blocked_cycle() {
    use Policy::*;
    let cases = [
        (RoundRobin, [0, 1, 2, 0, 1, 2]),
        (ReverseRoundRobin, [2, 1, 0, 2, 1, 0]),
        (DrainConsumer, [2, 2, 1, 1, 0, 0]),
        (ProducerFirst, [0, 0, 1, 1, 2, 2]),
    ];
    assert_eq!(Policy::ALL, cases.map(|(p, _)| p));
    for (policy, expected) in cases {
        let mut trace = Vec::new();
        let steps = run_kahn(policy, &[2, 2, 2], |i, pc| {
            assert_eq!(trace.iter().filter(|&&v| v == i).count(), pc);
            trace.push(i);
            Ok(())
        });
        assert_eq!(steps, Ok(6));
        assert_eq!(trace, expected);
        let mut channels = [
            BoundedStream::new(1).unwrap(),
            BoundedStream::new(1).unwrap(),
        ];
        let result = run_kahn(policy, &[2, 2], |i, pc| {
            if pc == 0 {
                channels[i].recv(&mut 0)
            } else {
                channels[1 - i].send(&mut 1)
            }
        });
        assert_eq!(result, Err(Error::Deadlock));
        assert!(channels.iter().all(|q| q.stats().stalls == 1));
        let full = run_kahn(policy, &[2, 2], |i, _| channels[i].send(&mut 7));
        assert_eq!(full, Err(Error::Deadlock));
        assert!(channels.iter().all(|q| q.len() == 1));
        assert_eq!(
            run_kahn(policy, &[1], |_, _| Err(Error::NonZeroTarget)),
            Err(Error::NonZeroTarget)
        );
        assert_eq!(
            run_kahn(policy, &[usize::MAX, 1], |_, _| unreachable!()),
            Err(Error::Size)
        );
    }
}

fn schedules() -> impl Iterator<Item = Schedule> {
    [1, 2, 4]
        .into_iter()
        .flat_map(|capacity| Policy::ALL.map(|policy| Schedule { policy, capacity }))
}

fn check_traffic(stats: &Stats, words: &[usize], frames: usize, capacity: usize) {
    assert_eq!(stats.channels.len(), words.len());
    assert_eq!(
        stats.island_steps,
        frames * (words.len() + 1) + 2 * words.iter().sum::<usize>()
    );
    for (ch, &count) in stats.channels.iter().zip(words) {
        assert_eq!(ch.transfers, count);
        assert_eq!(ch.occupancy, 0);
        assert!((1..=capacity).contains(&ch.peak_occupancy));
        assert!((1..=ch.peak_occupancy).contains(&ch.max_burst));
    }
}

#[test]
fn fft_stages_and_tap_banks_preserve_rounding_and_saturation() {
    let mut rng = Lcg(0x8439);
    for schedule in schedules() {
        for frame in 0..8 {
            let signal = core::array::from_fn(|i| match (frame, i) {
                (0, 1) => Cq15 {
                    re: i16::MIN,
                    im: i16::MAX,
                },
                (0, _) => Cq15::default(),
                _ => Cq15 {
                    re: rng.next_i16(),
                    im: rng.next_i16(),
                },
            });
            let fft = fft8_q15(&signal, schedule).unwrap();
            assert_eq!(fft.output, fft::fft_q15(&signal));
            check_traffic(&fft.stats, &[8; 3], 1, schedule.capacity);
            for ch in fft.stats.channels {
                let peak = if schedule.policy == Policy::ProducerFirst {
                    schedule.capacity
                } else {
                    1
                };
                assert_eq!((ch.peak_occupancy, ch.max_burst), (peak, peak));
            }
        }
        let x = [i16::MIN, i16::MIN, 1, -1, 0, i16::MAX, i16::MAX, -3, 4];
        for taps in [&[16384][..], &[32767, 32767], &[1, -2, -32768, 32767, 5]] {
            let fir = fir_q15(taps, &x, schedule).unwrap();
            assert_eq!(fir.output, fir::filter(taps, &x));
            check_traffic(
                &fir.stats,
                &[x.len() * taps.len(), 2 * x.len()],
                x.len(),
                schedule.capacity,
            );
        }
    }
}

#[test]
fn rfc8439_block_and_inverse_permutation_across_every_policy_pair() {
    let key = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let initial = chacha20::initial_state(&key, 1, &nonce);
    let expected = [
        0xe4e7f110, 0x15593bd1, 0x1fdd0f50, 0xc47120a3, 0xc7f4d1c7, 0x0368c033, 0x9aaa2204,
        0x4e6cd4c3, 0x466482d2, 0x09aa9f07, 0x05d7c214, 0xa2028bd9, 0xd19c12b5, 0xb94e16de,
        0xe883d0cb, 0x4e3c50a2,
    ];
    for schedule in schedules() {
        for input in [
            initial,
            [0; 16],
            [u32::MAX; 16],
            core::array::from_fn(|i| 1 << i),
        ] {
            let mut golden = input;
            chacha20::rounds(&mut golden);
            let run = chacha20_arx(input, schedule).unwrap();
            assert_eq!(run.output, golden);
            check_traffic(&run.stats, &[160; 3], 10, schedule.capacity);
            if input == initial {
                let block = core::array::from_fn(|i| run.output[i].wrapping_add(initial[i]));
                assert_eq!(block, expected);
                assert_eq!(block, chacha20::block_words(&key, 1, &nonce));
            }
            for policy in Policy::ALL {
                let undo =
                    chacha20_arx_inverse(run.output, Schedule { policy, ..schedule }).unwrap();
                assert_eq!(undo.output, input);
                check_traffic(&undo.stats, &[160; 3], 10, schedule.capacity);
            }
        }
    }
}

#[test]
fn signed_haar_reverses_odd_differences_and_wrapped_channels() {
    let m = wavelet::MAX_INT_INPUT;
    let input = [-m, m, 0, 0, -4, 7, 1, -2, m, -m];
    let golden = wavelet::haar_forward_int(&input);
    for schedule in schedules().chain([Schedule {
        policy: Policy::ProducerFirst,
        capacity: 3,
    }]) {
        let run = haar_lift(&input, schedule).unwrap();
        assert_eq!(run.output, golden);
        check_traffic(&run.stats, &[10; 2], 5, schedule.capacity);
        let (s, d) = run.output;
        for policy in Policy::ALL {
            let undo = haar_lift_inverse(&s, &d, Schedule { policy, ..schedule }).unwrap();
            assert_eq!(undo.output, input);
            assert_eq!(undo.output, wavelet::haar_inverse_int(&s, &d));
            check_traffic(&undo.stats, &[10; 2], 5, schedule.capacity);
        }
    }
}

#[test]
fn inverse_recomputes_quantized_couplings_in_reverse_layer_order() {
    let mut rng = Lcg(2505);
    for (seq_len, d_model, num_heads, num_layers) in [(1, 1, 1, 1), (3, 6, 3, 4), (5, 4, 2, 2)] {
        let config = Config {
            seq_len,
            d_model,
            num_heads,
            ffn_dim: 9,
            num_layers,
        };
        let model = RevTransformer::seeded(config, rng.next_u32()).unwrap();
        let input: Vec<_> = (0..2 * seq_len * d_model).map(|_| rng.next_i8()).collect();
        let mut golden = input.clone();
        model.forward(&mut golden).unwrap();
        let traffic = [input.len() * num_layers; 3];
        for schedule in schedules() {
            let run = rev_transformer(&model, &input, schedule).unwrap();
            assert_eq!(run.output, golden);
            check_traffic(&run.stats, &traffic, num_layers, schedule.capacity);
            for policy in Policy::ALL {
                let undo =
                    rev_transformer_inverse(&model, &run.output, Schedule { policy, ..schedule })
                        .unwrap();
                assert_eq!(undo.output, input);
                check_traffic(&undo.stats, &traffic, num_layers, schedule.capacity);
            }
        }
    }
}

#[test]
fn invalid_shapes_and_capacity_fail_before_scheduling() {
    let schedule = Schedule {
        policy: Policy::DrainConsumer,
        capacity: 1,
    };
    assert_eq!(fir_q15(&[], &[1], schedule), Err(Error::InvalidInput));
    let empty = fir_q15(&[1], &[], schedule).unwrap();
    assert!(empty.output.is_empty());
    assert_eq!(empty.stats.island_steps, 0);
    for x in [&[][..], &[1], &[i32::MIN, 0]] {
        assert_eq!(haar_lift(x, schedule), Err(Error::InvalidInput));
    }
    assert_eq!(
        haar_lift_inverse(&[0], &[], schedule),
        Err(Error::InvalidInput)
    );
    let config = Config {
        seq_len: 2,
        d_model: 1,
        num_heads: 1,
        ffn_dim: 1,
        num_layers: 1,
    };
    let model = RevTransformer::seeded(config, 42).unwrap();
    assert_eq!(
        rev_transformer(&model, &[1, 2], schedule),
        Err(Error::InvalidInput)
    );
    assert_eq!(
        chacha20_arx(
            [0; 16],
            Schedule {
                capacity: 0,
                ..schedule
            }
        ),
        Err(Error::ZeroCapacity)
    );
}

#[test]
fn report_counts_all_schedules_and_is_byte_stable() {
    let report = verify().unwrap();
    let json = report.render_json();
    let md = report.render_markdown();
    assert_eq!(json, verify().unwrap().render_json());
    assert_eq!(md, verify().unwrap().render_markdown());
    assert!(json.starts_with(r#"{"forward_parity":60,"roundtrips":144,"workloads":["#));
    assert_eq!(json.matches(r#""N_min_live":1"#).count(), 5);
    assert_eq!(json.matches(r#""forward":{"#).count(), 60);
    assert_eq!(json.matches(r#""zero_residual":true"#).count(), 204);
    assert_eq!(md.matches("12/12").count(), 5);
    assert_eq!(md.matches("48/48").count(), 3);
    for name in [
        "fft8_q15",
        "fir_q15",
        "chacha20_arx",
        "haar_lift",
        "rev_transformer",
    ] {
        assert!(json.contains(&format!(r#""name":"{name}""#)));
        assert!(md.contains(name));
    }
}
