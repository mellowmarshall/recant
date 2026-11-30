//! Large-batch scaling, `Config::repeat`, format-2 image round-trips, and
//! schedule-activity parity for multi-segment mapped loop programs (issue #850).

use crate::map::{example, lifted};
use recant_engine::controller::{self, Engine};
use recant_engine::counters::Activity;
use recant_engine::image::{MAGIC, MAGIC_V2, from_image, to_image};
use recant_engine::kernels::Plan;
use recant_engine::map::{map, map_on};
use recant_mir::wf;
use recant_workloads::qgemm::Lcg;

#[test]
fn popcount_1000_record_batch_one_pe_and_cluster_stays_constant_size() {
    let (_, module) = example("scoped/popcount");
    let c = wf::check(&module).expect("well formed");
    let mut g = Lcg(850);
    let recs: Vec<Vec<u32>> = (0..1000)
        .map(|_| vec![g.next_u32(), g.next_u32()])
        .collect();
    for (sites, per_rec) in [(1usize, 164u64), (2usize, 132u64)] {
        let m1 = map_on(&c, &[0, 1], &[recs[..1].to_vec()], sites).expect("1 rec");
        let m2 = map_on(&c, &[0, 1], &[recs[..2].to_vec()], sites).expect("2 recs");
        let m = map_on(&c, &[0, 1], std::slice::from_ref(&recs), sites).expect("1000 recs");
        assert_eq!(m.plan.config.segments.len(), 3, "K={sites} O(1) segments");
        assert_eq!(m.plan.config.segments, m2.plan.config.segments);
        assert_eq!(m.plan.config.repeat, 1000);
        assert_eq!(m.plan.config.cycles(), 1000 * per_rec);
        let img1 = to_image(&m1.plan.config);
        let img2 = to_image(&m2.plan.config);
        let img = to_image(&m.plan.config);
        assert_eq!(img1[0], MAGIC);
        assert_eq!(img[0], MAGIC_V2);
        assert_eq!(img.len(), img2.len(), "K={sites} image size O(1)");
        assert_eq!(img.len(), img1.len() + 1);
        let decoded = from_image(&img).expect("round-trips multi-segment config");
        assert_eq!(decoded, m.plan.config);

        let mut run = Plan {
            config: decoded,
            inputs: m.plan.inputs.clone(),
        }
        .execute()
        .expect("executes 1000 records");
        let got = &m.outputs(&run)[0];
        assert_eq!(got.len(), 1000);
        for (r, (out, inp)) in got.iter().zip(&recs).enumerate() {
            assert_eq!(
                out,
                &[inp[0], inp[1].wrapping_add(inp[0].count_ones())],
                "K={sites} record {r}"
            );
        }
        let k = run.engine.counters();
        assert_eq!(k.config_words, img.len() as u64);
        assert_eq!(
            Activity {
                latch_word_cycles: 0,
                ..k.forward.clone()
            },
            Activity::of_schedule(&m.plan.config),
            "K={sites} schedule activity"
        );
        let cycles = k.cycles;
        assert_eq!(run.engine.run(cycles, true).expect("backward"), cycles);
        assert_eq!(run.engine.state(), &run.initial);
        assert_eq!(
            run.engine.counters().backward,
            run.engine.counters().forward
        );
    }
}

#[test]
fn chacha20_1000_record_batch_and_memory_map_v2_image_load() {
    // 1,000-record ChaCha20 batch on auto K=2 (449-slot schedule): O(1) segments, image, slot_at.
    let l = lifted("kernels::chacha20::rounds");
    let cc = l.checked().expect("well formed");
    let recv: Vec<usize> = (0..16).collect();
    let mut g = Lcg(851);
    let chacha_recs: Vec<Vec<u32>> = (0..1000)
        .map(|_| (0..16).map(|_| g.next_u32()).collect())
        .collect();
    let c2 = map(&cc, &recv, &[chacha_recs[..2].to_vec()]).expect("2 chacha recs");
    let c1000 = map(&cc, &recv, &[chacha_recs]).expect("1000 chacha recs");
    assert_eq!(c1000.plan.config.segments.len(), 5);
    assert_eq!(c1000.plan.config.segments, c2.plan.config.segments);
    assert_eq!(c1000.plan.config.repeat, 1000);
    assert_eq!(c1000.plan.config.cycles(), 2_213_000);
    let cimg = to_image(&c1000.plan.config);
    assert_eq!(cimg[0], MAGIC_V2);
    assert_eq!(cimg.len(), to_image(&c2.plan.config).len());
    assert_eq!(
        from_image(&cimg).expect("decodes chacha"),
        c1000.plan.config
    );
    assert_eq!(
        c1000.plan.config.slot_at(0),
        c1000.plan.config.slot_at(999 * 2213)
    );
    assert_eq!(
        c1000.plan.config.slot_at(2212),
        c1000.plan.config.slot_at(1000 * 2213 - 1)
    );
    assert_eq!(c1000.plan.config.slot_at(2_213_000), None);
    assert_eq!(
        Activity::of_schedule(&c1000.plan.config).link_words,
        500 * Activity::of_schedule(&c2.plan.config).link_words
    );

    // Load a format-2 (MAGIC_V2) repeated loop image through the controller memory map.
    let (_, module) = example("scoped/popcount");
    let c = wf::check(&module).expect("well formed");
    let batch = vec![vec![0xf0f0_f0f0, 1], vec![0xffff_ffff, 2], vec![0, 5]];
    let m = map(&c, &[0, 1], &[batch]).expect("maps 3 recs");
    let img = to_image(&m.plan.config);
    assert_eq!(img[0], MAGIC_V2);
    let mut e = Engine::new();
    e.write32(controller::CONFIG_CTRL, 1);
    for w in img {
        e.write32(controller::CONFIG_DATA, w);
    }
    e.write32(controller::CONFIG_CTRL, 2);
    assert_eq!(e.read32(controller::STATUS) & 8, 8, "configured v2");
    let (port, words) = &m.plan.inputs[0];
    for &w in words {
        e.write32(controller::PORT_BASE + 8 * *port as u32, w);
    }
    e.write32(controller::RUN_CYCLES, u32::MAX);
    e.write32(controller::CTRL, 1);
    assert_eq!(e.read32(controller::STATUS) & 3, 1, "done, no fault");
    assert_eq!(
        u64::from(e.read32(controller::CYCLE_LO)),
        m.plan.config.cycles()
    );
    let count = e.read32(controller::COUNT_BASE + 4 * *port as u32);
    assert_eq!(count, 6);
    let out: Vec<u32> = (0..count)
        .map(|_| e.read32(controller::PORT_BASE + 8 * *port as u32 + 4))
        .collect();
    assert_eq!(out, vec![0xf0f0_f0f0, 17, 0xffff_ffff, 34, 0, 5]);
}
