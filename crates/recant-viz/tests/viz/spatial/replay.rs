use super::{ProvenanceTag, RegionOp, SpatialDashboard, strict_verify};
use recant_viz::VizError;
use std::collections::VecDeque;

pub(super) fn rename_ids(d: &mut SpatialDashboard, region: &str, channel: &str) {
    let old_region = std::mem::replace(&mut d.topology.regions[0].id, region.into());
    let old_channel = std::mem::replace(&mut d.topology.channels[0].id, channel.into());
    d.timeline.regions[0].id = region.into();
    d.timeline.channels[0].id = channel.into();
    for (edge, track) in d.topology.channels.iter_mut().zip(&mut d.timeline.channels) {
        if edge.src == old_region {
            edge.src = region.into();
            track.src = region.into();
        }
    }
    for step in &mut d.timeline.steps {
        for ev in &mut step.region_events {
            if ev.region_id == old_region {
                ev.region_id = region.into();
            }
            if ev.channel_id.as_ref() == Some(&old_channel) {
                ev.channel_id = Some(channel.into());
            }
        }
        for sample in &mut step.channel_occupancies {
            if sample.channel_id == old_channel {
                sample.channel_id = channel.into();
            }
        }
    }
}

#[test]
fn dashboard_requires_matching_provenance_and_labels_both_modes() {
    use ProvenanceTag::{CalibratedSim, UncalibratedAnalytical};
    let mut demo = SpatialDashboard::demo();
    for (tag, other, badge, model) in [
        (
            CalibratedSim,
            UncalibratedAnalytical,
            "[S] CALIBRATED",
            "[S] Calibrated",
        ),
        (
            UncalibratedAnalytical,
            CalibratedSim,
            "[I] UNCALIBRATED",
            "[I] Analytical",
        ),
    ] {
        demo.topology.provenance = tag;
        demo.timeline.provenance = other;
        assert!(matches!(
            demo.render(),
            Err(VizError::InvalidParameter {
                field: "timeline.provenance",
                ..
            })
        ));
        demo.timeline.provenance = tag;
        let out = demo.render().unwrap();
        strict_verify(&out);
        assert!(out.json.contains(&format!(r#""provenance":"{badge}""#)));
        assert!(
            out.html
                .contains(&format!(r#"<strong class="prov">{badge}</strong>"#))
        );
        assert!(out.html.contains(&format!(
            r#"<span class="anchor">{model} Edition 2028 spatial model</span>"#
        )));
        assert!(
            out.html
                .contains(&format!(r#"data-calibrated="{}""#, tag.is_calibrated()))
        );
        assert!(!out.html.contains(other.badge()));
    }
}

#[test]
fn dashboard_rejects_overflow_in_the_link_sum() {
    let mut demo = SpatialDashboard::demo();
    demo.topology.channels[0].pj_per_word = 1e308;
    demo.topology.channels[1].pj_per_word = 1e308;
    assert!(matches!(
        demo.render(),
        Err(VizError::InvalidParameter {
            field: "total_pj",
            ..
        })
    ));
}

#[test]
fn conservation_requires_exact_checked_token_balance() {
    let mut d = SpatialDashboard::demo();
    assert!(d.timeline.conservation.is_zero_residual());
    d.timeline.conservation.forward_tokens += 1;
    assert!(!d.timeline.conservation.is_zero_residual());
    let out = d.render().unwrap();
    assert!(out.timeline_svg.contains(r#"data-zero-residual="false""#));
    assert!(out.json.contains(r#""zero_residual":false"#));
    assert!(!out.html.contains("ZERO-RESIDUAL"));
    assert!(out.timeline_svg.contains("TOKEN IMBALANCE"));
    let c = &mut d.timeline.conservation;
    c.forward_tokens = 0;
    c.reverse_tokens = u64::MAX;
    c.committed_tokens = 1;
    assert!(!c.is_zero_residual());
    c.forward_tokens = u64::MAX;
    assert!(!c.is_zero_residual());
    c.committed_tokens = 0;
    assert!(c.is_zero_residual());
}

#[test]
fn replay_demo_fifo_tokens_stalls_and_reverse_history_at_every_tick() {
    use RegionOp::*;
    let demo = SpatialDashboard::demo();
    let tl = &demo.timeline;
    assert_eq!(tl.steps.len(), 12);
    let (mut sent, mut undone, mut committed) = (0, 0, 0);
    for ch in &tl.channels {
        let mut fifo = VecDeque::new();
        let mut received = Vec::new();
        let mut live = Vec::new();
        for step in &tl.steps {
            let mut stalled = false;
            for event in step
                .region_events
                .iter()
                .filter(|e| e.channel_id.as_ref() == Some(&ch.id))
            {
                match event.op {
                    Send => {
                        fifo.push_back(step.tick);
                        live.push(step.tick);
                        sent += 1;
                    }
                    Recv => received.push(fifo.pop_front().expect("receive from empty channel")),
                    Unrecv => {
                        fifo.push_front(received.pop().expect("receive missing from history"))
                    }
                    Unsend => {
                        let token = fifo.pop_back().expect("unsend from empty channel");
                        assert_eq!(Some(token), live.pop());
                        undone += 1;
                    }
                    Commit => {
                        let token = fifo.pop_front().expect("commit from empty channel");
                        assert_eq!(token, live.remove(0));
                        assert!(
                            demo.topology
                                .channels
                                .iter()
                                .any(|edge| edge.id == ch.id && edge.has_commit_horizon)
                        );
                        committed += 1;
                    }
                    SendStall => {
                        assert_eq!(fifo.len(), ch.capacity as usize);
                        stalled = true;
                    }
                    RecvStall => {
                        assert!(fifo.is_empty());
                        stalled = true;
                    }
                    Idle | Compute => panic!("local operation refers to a FIFO"),
                }
                assert!(fifo.len() <= ch.capacity as usize);
            }
            assert_eq!(step.channel_occupancies.len(), tl.channels.len());
            let sample = step
                .channel_occupancies
                .iter()
                .find(|o| o.channel_id == ch.id)
                .unwrap();
            assert_eq!(
                sample.occupancy as usize,
                fifo.len(),
                "{} tick {}",
                ch.id,
                step.tick
            );
            assert_eq!(sample.stalled, stalled);
        }
        assert!(fifo.is_empty() && received.is_empty() && live.is_empty());
    }
    assert_eq!(sent, undone + committed);
    assert_eq!(committed, 2);
    let c = tl.conservation;
    assert_eq!(
        (c.forward_tokens, c.reverse_tokens, c.committed_tokens),
        (sent, undone, committed)
    );
    assert!(c.is_zero_residual());
}
