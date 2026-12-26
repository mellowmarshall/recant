use super::*;

#[test]
fn a_kept_card_keeps_version_1_and_a_refit_card_does_not() {
    let list = [("a", fingerprint("card a"))];
    assert!(kept("card a", &list));
    assert!(!kept("card b", &list));
    assert!(!kept("card a ", &list));
}

#[test]
fn a_card_off_the_kept_list_is_keyed() {
    assert_eq!(keyed("refit card"), Some("refit card".into()));
    assert_ne!(suffix("refit card A"), suffix("refit card B"));
    assert_eq!(
        suffix("refit card A"),
        format!(" card {:016x}", fingerprint("refit card A"))
    );
    assert!(suffix("refit card").starts_with(" card "));
}

#[test]
fn the_typical_key_holds_the_card_only_when_it_is_not_kept() {
    let list = [("tt", fingerprint(&sample_card(1.80)))];
    assert_eq!(at_with(sample_card(1.80), Cond::TYPICAL, &list), None);
    assert_eq!(
        at_with(sample_card(1.81), Cond::TYPICAL, &list).as_deref(),
        Some(sample_card(1.81).as_str())
    );
    let hot = Cond {
        corner: "TT",
        temp: 125.0,
    };
    assert!(at_with(sample_card(1.80), hot, &list).is_some());
}

#[test]
fn a_kept_binary_keeps_the_card_alone_and_another_binary_adds_its_line() {
    assert_eq!(fingerprint_bytes(b"card a"), fingerprint("card a"));
    let card = sample_card(1.80);
    let bin = |b: &[u8]| (fingerprint_bytes(b), b.len());
    let list = [("bin", fingerprint_bytes(b"osdi v1"))];
    assert_eq!(with_osdi(bin(b"osdi v1"), card.clone(), &list), card);
    let other = with_osdi(bin(b"osdi v2"), card.clone(), &list);
    assert_eq!(
        other,
        format!(
            "{card}\n* osdi {:016x} 7 bytes\n",
            fingerprint_bytes(b"osdi v2")
        )
    );
    assert_ne!(other, with_osdi(bin(b"osdi v3"), card.clone(), &list));
    let cards = [("tt", fingerprint(&card))];
    assert_eq!(at_with(other.clone(), Cond::TYPICAL, &cards), Some(other));
}

#[test]
fn the_model_text_reads_the_card_and_the_binary_and_fails_without_them() {
    let dir = std::env::temp_dir().join(format!("recant-osdi-key-{}", std::process::id()));
    let kept_bin = sample_tools(&dir, "a", &sample_card(1.80), b"no real binary");
    let text = model_text(&kept_bin).unwrap();
    assert!(text.starts_with(&sample_card(1.80)) && text.contains("* osdi "));
    std::fs::write(&kept_bin.osdi, b"another binary, longer").unwrap();
    assert_ne!(model_text(&kept_bin).unwrap(), text);
    let mut gone = kept_bin.clone();
    gone.osdi = dir.join("none.osdi");
    assert!(model_text(&gone).is_err());
    gone = kept_bin.clone();
    gone.models = dir.join("none.lib");
    assert!(model_text(&gone).is_err());
    assert!(at(&gone, Cond::TYPICAL).is_err());
}

#[test]
fn check_lal2_bench_and_bench_suffix_separate_devices_and_reject_mismatches() {
    let dir = std::env::temp_dir().join(format!("recant-bck-bench-{}", std::process::id()));
    let tl = sample_tools(&dir, "t", &sample_card(1.80), b"osdi");
    let sram_vf = sample_bench(
        &dir,
        "sv",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    let sram_load = sample_bench(
        &dir,
        "sl",
        Flavor::Sram,
        ("TT", 25.0),
        (-0.0161, -0.0062),
        &tl,
    );
    assert!(check_lal2_bench(&sram_vf, Flavor::Sram).is_ok());
    assert!(check_lal2_bench(&sram_vf, Flavor::Lvt).is_err());
    assert_ne!(bench_suffix(&sram_vf), bench_suffix(&sram_load));
    assert!(bench_suffix(&sram_vf).starts_with(" bench "));
    let mk_setup = |f: Flavor, gate_cap: f64, fo: Fanout| {
        let (nm, pm) = f.models();
        Setup {
            pair: crate::devices::Pair {
                nmos: crate::devices::Device {
                    model: nm,
                    l: 2e-8,
                    nfin: 1,
                },
                pmos: crate::devices::Device {
                    model: pm,
                    l: 2e-8,
                    nfin: 1,
                },
            },
            temp: 25.0,
            gate_cap,
            fanout: fo,
            family: Family::Lal2,
        }
    };
    let s_sram = mk_setup(Flavor::Sram, 9.665516666666668e-17, Fanout::Own);
    let sh_sram = (0.0002797209910631645, -0.008128221593569771);
    let s_lvt = mk_setup(Flavor::Lvt, 1.0719633333333335e-16, Fanout::Own);
    let sh_lvt = (-0.0161, -0.0062);
    let mut kb_sram = sample_bench(&dir, "kbs", Flavor::Sram, ("TT", 25.0), sh_sram, &tl);
    kb_sram.setup = s_sram.clone();
    let mut kb_lvt = sample_bench(&dir, "kbl", Flavor::Lvt, ("TT", 25.0), sh_lvt, &tl);
    kb_lvt.setup = s_lvt.clone();
    assert_eq!(bench_suffix(&kb_sram), "");
    assert_eq!(bench_suffix(&kb_lvt), "");
    assert_ne!(bench_suffix_of(Flavor::Lvt, &s_sram, sh_sram), "");
    assert_ne!(bench_suffix_of(Flavor::Sram, &s_lvt, sh_lvt), "");
    let c_sfx = format!(" card {:016x}", fingerprint("standin"));
    assert_eq!(vf_suffix(&kb_sram, Flavor::Sram, "TT", "standin"), c_sfx);
    assert!(vf_suffix(&kb_sram, Flavor::Lvt, "TT", "standin").starts_with(" bench "));
    assert!(vf_suffix(&kb_sram, Flavor::Sram, "FS", "standin").starts_with(" bench "));
    let mut bad_tg = sample_bench(&dir, "bt", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
    bad_tg.tg.flavor = Flavor::Lvt;
    assert!(check_lal2_bench(&bad_tg, Flavor::Sram).is_err());
    let mut bad = sample_bench(&dir, "bn", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
    bad.setup.pair.nmos.model = "nmos_lvt".into();
    assert!(check_lal2_bench(&bad, Flavor::Sram).is_err());
    let mut bad_p = sample_bench(&dir, "bp", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
    bad_p.setup.pair.pmos.model = "pmos_lvt".into();
    assert!(check_lal2_bench(&bad_p, Flavor::Sram).is_err());
    let s2 = sample_bench(&dir, "s2", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl)
        .of_family(Family::S2lal);
    assert!(check_lal2_bench(&s2, Flavor::Sram).is_err());
}
