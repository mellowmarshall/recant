#![doc = "Application parity, bounded traffic and commit boundaries on the reference kernels."]

use recant_workloads::fft::{self, Cq15};
use recant_workloads::qconv::{self, Conv2dParams, Filter, QTensor};
use recant_workloads::qgemm::{GemmInput, Lcg};
use recant_workloads::quant::{Activation, Requant, requantize};
use recant_workloads::spatial_apps::run::{Frame, Ingress, Stage};
use recant_workloads::spatial_apps::{
    Error, Link, Policy, Run, Schedule, aead_island, auv_ekf_island, hetero_dsp_island,
    navigation_run, qconv_tile_island, verify,
};
use recant_workloads::spatial_pipelines::SpatialPipelineError as Fault;
use recant_workloads::{aead, chacha20, crc32, fir, poly1305, wavelet};

const ONE: Schedule = Schedule {
    capacity: 1,
    policy: Policy::ProducerFirst,
};

fn sweep(full: usize, mut run: impl FnMut(Schedule)) {
    for capacity in [1, 2, 4, full] {
        for policy in [
            Policy::RoundRobin,
            Policy::DrainConsumer,
            Policy::ProducerFirst,
        ] {
            run(Schedule { capacity, policy });
        }
    }
}

fn traffic<T>(run: &Run<T>, schedule: Schedule, counts: &[usize]) {
    let steps = 2 * counts.iter().sum::<usize>() + counts.len() + 1;
    assert_eq!(run.stats.island_steps, steps);
    assert_eq!(run.backward_steps, steps);
    assert_eq!(run.stats.channels.len(), counts.len());
    assert_eq!(run.links.len(), counts.len());
    for (ch, &words) in run.stats.channels.iter().zip(counts) {
        assert_eq!(ch.transfers, words);
        assert_eq!(ch.occupancy, 0);
        assert!((1..=words.min(schedule.capacity)).contains(&ch.peak_occupancy));
        match schedule.policy {
            Policy::ProducerFirst => {
                assert_eq!(ch.peak_occupancy, words.min(schedule.capacity));
                assert_eq!(ch.stalls, words.saturating_sub(schedule.capacity));
            }
            Policy::DrainConsumer => {
                assert_eq!(ch.peak_occupancy, 1);
                assert!(ch.stalls >= words);
            }
            _ => assert_eq!(ch.peak_occupancy, 1),
        }
    }
}

#[test]
fn aead_matches_seal_and_open_across_block_and_padding_boundaries() {
    let mut rng = Lcg(8439);
    let key = core::array::from_fn(|_| rng.next_i8() as u8);
    let aad = rng.bytes(17);
    for len in [15, 16, 17, 63, 64, 65, 114, 265] {
        let nonce = core::array::from_fn(|_| rng.next_i8() as u8);
        let packet = rng.bytes(len);
        let golden = aead::seal(&key, &nonce, &aad, &packet);
        sweep(len, |schedule| {
            let result = aead_island(&key, &nonce, &aad, &packet, schedule).unwrap();
            traffic(&result, schedule, &[len]);
            assert_eq!(result.output, golden);
            let (ciphertext, tag) = result.output;
            assert_eq!(
                aead::open(&key, &nonce, &aad, &ciphertext, &tag).unwrap(),
                packet
            );
        });
    }
}

#[test]
fn navigation_preserves_covariance_status_and_pid_history_over_three_ticks() {
    let (start, fixes) = navigation_run();
    sweep(23, |schedule| {
        let mut state = start.clone();
        let mut reference = start.clone();
        for (i, fix) in fixes.into_iter().enumerate() {
            let expected = reference.tick(fix.measurement, fix.setpoint);
            assert_eq!(
                (expected.predict, expected.update, expected.kind),
                (0, 0, 2)
            );
            if i == 2 {
                assert_eq!(expected.thrust, [32767, -32768]);
            }
            let result = auv_ekf_island(&state, fix, schedule).unwrap();
            traffic(&result, schedule, &[21, 23]);
            assert_eq!(result.output.tick, expected);
            assert_eq!(result.output.state, reference);
            state = result.output.state;
        }
    });
}

#[test]
fn navigation_propagates_prediction_and_update_faults() {
    let (mut state, fixes) = navigation_run();
    for (x, codes) in [
        ([i32::MAX, 0, 65536, 0], (1, 0)),
        ([i32::MAX, i32::MAX, 0, 0], (0, 1)),
        ([i32::MAX, i32::MAX, 65536, 0], (1, 1)),
    ] {
        state.ekf.x = x.to_vec();
        let mut golden = state.clone();
        let tick = golden.tick(fixes[0].measurement, fixes[0].setpoint);
        assert_eq!((tick.predict, tick.update), codes);
        let result = auv_ekf_island(&state, fixes[0], ONE).unwrap();
        assert_eq!(result.output.tick, tick);
        assert_eq!(result.output.state, golden);
    }
}

#[test]
fn im2col_mac_and_channel_scaling_match_direct_padded_convolution() {
    let tile = GemmInput::tile();
    let (_, _, out) = tile.operands();
    let filter = Filter {
        shape: [4, 2, 2, 4],
        data: tile.w.clone(),
    };
    let image = QTensor::new([1, 4, 4, 4], tile.a.clone(), tile.za);
    for params in [
        Conv2dParams {
            stride: [1, 2],
            pad: [0, 1, 1, 0],
        },
        Conv2dParams {
            stride: [1, 1],
            pad: [0; 4],
        },
    ] {
        let golden = qconv::conv2d(&image, &filter, &tile.bias, &params, &out);
        let (patches, _) = qconv::im2col(&image, 2, 2, &params);
        sweep(patches.len(), |schedule| {
            let run =
                qconv_tile_island(&image, &filter, &tile.bias, &params, &out, schedule).unwrap();
            traffic(&run, schedule, &[patches.len(), golden.data.len()]);
            assert_eq!(run.output, golden);
        });
    }
}

#[test]
fn six_stage_crc_matches_sequential_q15_chain_at_each_frame_size() {
    let mut rng = Lcg(2649);
    let taps = [32767, -16384, 8192, 12345, -32768];
    for n in [8, 32, 128] {
        let x: Vec<_> = (0..n).map(|_| rng.next_i16()).collect();
        let filtered: Vec<_> = fir::filter(&taps, &x)
            .into_iter()
            .map(|re| Cq15 { re, im: 0 })
            .collect();
        let mut components = Vec::new();
        for bin in fft::fft_q15(&filtered) {
            components.push(i32::from(bin.re));
            components.push(i32::from(bin.im));
        }
        let (mut band, detail) = wavelet::haar_forward_int(&components);
        band.extend(detail);
        let scale = Requant::from_real(1.0 / 256.0);
        let bytes: Vec<_> = band
            .iter()
            .map(|&v| requantize(v, scale, 0, Activation::NONE) as u8)
            .collect();
        let golden = crc32::checksum_table(&bytes);
        sweep(2 * n, |schedule| {
            let result = hetero_dsp_island(&taps, &x, schedule).unwrap();
            traffic(&result, schedule, &[n, 2 * n, 2 * n, 2 * n, 4]);
            assert_eq!(result.output, golden);
            assert_eq!(
                result.links,
                [
                    Link::Wire,
                    Link::Interposer25D,
                    Link::HybridBond3D,
                    Link::WdmPhotonic,
                    Link::Wire
                ]
            );
        });
    }
}

#[test]
fn undo_before_commit_and_refuse_replaying_a_tag_or_crc_after_commit() {
    let key = [0x80; 32];
    let nonce = [7; 12];
    let input = Lcg(8439).bytes(113);
    let crypt = |data: &[u8]| chacha20::encrypt(&key, 1, &nonce, data);
    let stages = [Stage {
        link: Link::Wire,
        reads: input.len(),
        writes: input.len(),
        compute: &crypt,
        inverse: Some(&crypt),
    }];
    let golden = aead::seal(&key, &nonce, b"header", &input);
    sweep(input.len(), |schedule| {
        let forward = || {
            Frame::forward(
                Ingress::Source(&input),
                &stages,
                input.len(),
                schedule,
                crc32::checksum,
            )
            .unwrap()
        };
        let mut uncommitted = forward();
        assert_eq!(uncommitted.backward(), Ok(2 * input.len() + 2));
        assert_eq!(uncommitted.backward(), Err(Fault::Residual.into()));
        assert_eq!(uncommitted.commit(), Err(Fault::Residual.into()));
        let mut sealed = Frame::forward(
            Ingress::Source(&input),
            &stages,
            input.len(),
            schedule,
            |data| {
                poly1305::mac(
                    &poly1305::key_gen(&key, &nonce),
                    &aead::mac_data(b"header", data),
                )
            },
        )
        .unwrap();
        assert_eq!(sealed.commit().unwrap().output, golden.1);
        assert_eq!(sealed.backward(), Err(Error::CommitHorizon));
        assert_eq!(sealed.commit(), Err(Error::CommitHorizon));
        let mut crc = forward();
        assert_eq!(
            crc.commit().unwrap().output,
            crc32::checksum_table(&golden.0)
        );
        assert_eq!(crc.backward(), Err(Error::CommitHorizon));
    });
}

#[test]
fn bad_inverse_cannot_publish_or_leave_a_reusable_frame() {
    let input = Lcg(2649).bytes(65);
    let stages = [Stage {
        link: Link::Wire,
        reads: 65,
        writes: 65,
        compute: &|data| chacha20::encrypt(&[0; 32], 1, &[0; 12], data),
        inverse: Some(&|data| chacha20::encrypt(&[0; 32], 2, &[0; 12], data)),
    }];
    let mut frame =
        Frame::forward(Ingress::Source(&input), &stages, 65, ONE, crc32::checksum).unwrap();
    let result = frame.commit();
    assert!(matches!(
        result,
        Err(Error::Pipeline(Fault::Restoration(_)))
    ));
    assert_eq!(frame.backward(), Err(Fault::Residual.into()));
}

#[test]
fn reject_unseeded_cycle_mismatched_word_counts_and_wrong_transport() {
    let bytes = Lcg(2649).bytes(64);
    let crypt = |data: &[u8]| chacha20::encrypt(&[0; 32], 1, &[0; 12], data);
    let mut stages = [Stage {
        link: Link::Wire,
        reads: 64,
        writes: 64,
        compute: &crypt,
        inverse: Some(&crypt),
    }];
    let source = || Ingress::Source(&bytes);
    assert_eq!(
        Frame::forward(Ingress::Feedback, &stages, 64, ONE, crc32::checksum).err(),
        Some(Fault::Deadlock.into())
    );
    assert_eq!(
        Frame::forward(source(), &stages, 63, ONE, crc32::checksum).err(),
        Some(Fault::Residual.into())
    );
    stages[0].link = Link::WdmPhotonic;
    assert_eq!(
        Frame::forward(source(), &stages, 64, ONE, crc32::checksum).err(),
        Some(Fault::InvalidInput.into())
    );
    stages[0].writes = 63;
    assert_eq!(
        Frame::forward(source(), &stages, 63, ONE, crc32::checksum).err(),
        Some(Fault::Residual.into())
    );
    stages[0].reads = 65;
    assert_eq!(
        Frame::forward(source(), &stages, 63, ONE, crc32::checksum).err(),
        Some(Fault::Residual.into())
    );
}

#[test]
fn reject_zero_depth_invalid_lengths_and_dimensions_without_kernel_panics() {
    let invalid = Error::Pipeline(Fault::InvalidInput);
    let zero = Schedule { capacity: 0, ..ONE };
    let msg = Lcg(2649).bytes(64);
    assert_eq!(
        aead_island(&[0; 32], &[0; 12], &[], &msg, zero).unwrap_err(),
        Fault::ZeroCapacity.into()
    );
    assert_eq!(
        aead_island(&[0; 32], &[0; 12], &[], &[], ONE).unwrap_err(),
        invalid
    );
    let (mut state, fixes) = navigation_run();
    state.ekf.x.pop();
    assert_eq!(auv_ekf_island(&state, fixes[0], ONE).unwrap_err(), invalid);
    for bad in [0, 1, 3, fft::MAX_LEN + 1] {
        assert_eq!(
            hetero_dsp_island(&[32767], &vec![0; bad], ONE).unwrap_err(),
            invalid
        );
    }
    assert_eq!(hetero_dsp_island(&[], &[1, 2], ONE).unwrap_err(), invalid);
    let tile = GemmInput::tile();
    let (_, _, out) = tile.operands();
    let filter = Filter {
        shape: [4, 2, 2, 4],
        data: tile.w.clone(),
    };
    let mut input = QTensor::new([1, 4, 4, 4], tile.a.clone(), tile.za);
    let mut params = Conv2dParams {
        stride: [0, 1],
        pad: [0; 4],
    };
    assert_eq!(
        qconv_tile_island(&input, &filter, &tile.bias, &params, &out, ONE).unwrap_err(),
        invalid
    );
    params.stride = [1, 1];
    input.data.pop();
    assert_eq!(
        qconv_tile_island(&input, &filter, &tile.bias, &params, &out, ONE).unwrap_err(),
        invalid
    );
    params.pad[1] = usize::MAX;
    assert_eq!(
        qconv_tile_island(&input, &filter, &tile.bias, &params, &out, ONE).unwrap_err(),
        Fault::Size.into()
    );
}

#[test]
fn reports_escape_labels_and_reproduce_all_48_measurements() {
    let mut report = verify().unwrap();
    let json = report.render_json();
    let md = report.render_markdown();
    let again = verify().unwrap();
    assert_eq!(again.render_json(), json);
    assert_eq!(again.render_markdown(), md);
    assert!(json.starts_with(r#"{"edition":"2028","#));
    for app in [
        "aead_island",
        "auv_ekf_island",
        "qconv_tile_island",
        "hetero_dsp_island",
    ] {
        assert_eq!(json.matches(app).count(), 12);
        assert_eq!(md.matches(app).count(), 12);
    }
    for policy in ["RoundRobin", "ConsumerFirst", "ProducerFirst"] {
        assert_eq!(json.matches(policy).count(), 16);
        assert_eq!(md.matches(policy).count(), 16);
    }
    for field in ["bit_exact", "restored", "rollback_refused"] {
        assert_eq!(json.matches(&format!(r#""{field}":true"#)).count(), 48);
    }
    assert_eq!(json.matches(r#""full":true"#).count(), 12);
    assert_eq!(md.matches(" (full)").count(), 12);
    assert!(json.contains(r#""throughput":0.33236152,"stalls":113,"peak_occupancy":1"#));
    assert!(md.contains(
        "| `aead_island` | 1 | ProducerFirst | 230 | 0.33236152 | 113 | 1 | yes | yes |"
    ));
    report.title = "α\u{0}\t\n\r\u{1f}\"\\|<b>&`".into();
    let json = report.render_json();
    assert!(json.contains(r#""title":"α\u0000\u0009\u000a\u000d\u001f\"\\|<b>&`""#));
    assert!(!json.trim_end().contains(char::is_control));
    let escaped = report.render_markdown();
    assert!(escaped.starts_with(r#"# α     \"\\\|&lt;b&gt;&amp;\`"#));
    assert_eq!(escaped.lines().count(), md.lines().count());
}
