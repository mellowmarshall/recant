use super::*;
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_slow_block_seg::restart;
use crate::devices::{Device, Pair};

#[test]
fn full_chain_deck_keeps_all_152_devices_and_internal_nodes() {
    let pair = Pair {
        nmos: Device {
            model: "nmos_sram".into(),
            l: 21e-9,
            nfin: 1,
        },
        pmos: Device {
            model: "pmos_sram".into(),
            l: 21e-9,
            nfin: 1,
        },
    };
    let timing = bc::timing(&px::PICKS[0]);
    let stage = Stage::of_data().unwrap();
    let design = with_traps(&bank_design(0, &stage), TRAP_CM);
    let split = Split {
        c_block: 1e-15,
        replicas: 4700,
        rest: crate::bank::Load {
            c: 15.3e-12,
            tau: stage.tau,
        },
    };
    let drive = Drive::locked(&design, &split, &[Cx::default(); ORDER + 1]);
    for len in [8, 32, 64] {
        let chain = symtree_unit_chain(len).unwrap();
        let body = cr::deck(
            &chain,
            &pair,
            &timing,
            Some(&wiring(Quantile::Median).unwrap()),
        );
        let coupled = deck::deck(
            &body,
            &design,
            &timing,
            &[Rail {
                ph: PHASE,
                split: &split,
                drive: deck::sines(&design, &timing, PHASE, &drive),
                even: None,
            }],
        )
        .unwrap();
        let devices: Vec<_> = coupled
            .lines()
            .filter(|l| l.starts_with('N'))
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .collect();
        assert_eq!(devices.len(), 152);
        assert_eq!(devices.iter().filter(|w| w[5] == "nmos_sram").count(), 92);
        assert_eq!(devices.iter().filter(|w| w[5] == "pmos_sram").count(), 60);
        assert!(coupled.contains("Vph0 ph0 bk0 0\nFblk0 0 bk0 Vph0 4699\n"));
        let nodes = block_states(&body);
        let driven: Vec<_> = body
            .lines()
            .filter(|l| l.starts_with('V'))
            .filter_map(|l| l.split_whitespace().nth(1))
            .collect();
        for dev in &devices {
            for node in &dev[1..5] {
                if *node != "0" && !driven.contains(node) {
                    assert!(nodes.contains(&node.to_ascii_lowercase()), "missing {node}");
                }
            }
        }
        let state = nodes.iter().map(|n| (n.clone(), 0.0)).collect::<Vec<_>>();
        let restarted = restart(&coupled, &state);
        for n in nodes {
            assert_eq!(restarted.matches(&format!("v({n})=0e0")).count(), 1);
        }
        assert!(!restarted.contains(".nodeset "));
    }
}
