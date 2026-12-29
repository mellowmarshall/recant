//! Live checks of compiled macros on ngspice 45.2 with the GF180MCU BSIM4
//! models and on the foundry KLayout DRC and LVS decks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use recant_layout::r4lal::compile::SiliconBuild;
use recant_netlist::r4lal_spice::{SpiceDut, emit_r4lal_testbench_for_dut};
use recant_spice::asap7::tools_dir;
use recant_spice::gf180_r4lal::Gf180Pdk;
use recant_spice::ngspice;

const VDD_V: f64 = 1.9;
const FREQ_HZ: f64 = 1.0e6;
const WORKERS: usize = 4;
const MIN_RECOVERY: f64 = 0.90;
const RUN_BYTES: u64 = 1 << 30;
const MIN_DRC_RULES: usize = 690;

pub struct Macro {
    pub build: SiliconBuild,
    pub vectors: Vec<Vec<u32>>,
    pub star: bool,
}

struct Job<'a> {
    build: &'a SiliconBuild,
    text: &'a str,
    seed: Vec<u32>,
    want: Vec<u32>,
    reverse: bool,
}

fn bits(words: &[u32], width: usize) -> Vec<bool> {
    let word = |w: &u32| {
        let w = *w;
        (0..width).map(move |k| (w >> k) & 1 == 1)
    };
    words.iter().flat_map(word).collect()
}

fn rails(values: &BTreeMap<String, f64>, tag: &str, count: usize) -> Result<Vec<bool>, String> {
    (0..count)
        .map(|k| {
            let v = |r: &str| values.get(&format!("v_{tag}_{k}_{r}")).copied();
            match (v("h"), v("l")) {
                (Some(h), Some(l)) if h > 0.95 * VDD_V && l.abs() < 0.05 * VDD_V => Ok(true),
                (Some(h), Some(l)) if l > 0.95 * VDD_V && h.abs() < 0.05 * VDD_V => Ok(false),
                other => Err(format!(
                    "{tag}_{k} is not a valid dual-rail level: {other:?}"
                )),
            }
        })
        .collect()
}

fn simulate(job: &Job<'_>, tool: &Path, header: &str) -> Result<f64, String> {
    let net = &job.build.net;
    let dut = SpiceDut {
        name: &net.name,
        text: job.text,
        klu: false,
        temp_c: 27.0,
        reltol: 1e-4,
    };
    let seed = bits(&job.seed, net.width);
    let deck = emit_r4lal_testbench_for_dut(net, &dut, header, VDD_V, FREQ_HZ, job.reverse, &seed)?;
    let out = ngspice::run(tool, &tools_dir(), &deck).map_err(|e| e.to_string())?;
    let values = ngspice::values(&out);
    let tag = if job.reverse { "in" } else { "out" };
    let got = rails(&values, tag, seed.len())?;
    if got != bits(&job.want, net.width) {
        return Err(format!("{tag} bits {got:?}, want {:?}", job.want));
    }
    let scratch = rails(&values, &format!("scr_{tag}"), net.scratch_inputs.len())?;
    if scratch.contains(&true) {
        return Err("scratch did not return to zero".into());
    }
    let sum = |key: &str| -> Result<f64, String> {
        let one = |p: usize| values.get(&format!("e_{key}_p{p}")).copied();
        (0..4)
            .map(|p| one(p).ok_or_else(|| format!("no e_{key}_p{p}")))
            .sum()
    };
    let (delivered, lost) = (sum("del")?, sum("net")?);
    if delivered <= 0.0 || lost <= 0.0 {
        return Err(format!(
            "unphysical energy: {delivered:e} J in, {lost:e} J lost"
        ));
    }
    Ok(1.0 - lost / delivered)
}

/// Run every vector forward and its image in reverse, require exact bits and
/// clean scratch, and return each macro's `[forward, reverse]` recovery per vector.
pub fn check_spice(macros: &[Macro]) -> Vec<Vec<[f64; 2]>> {
    let tool = tools_dir().join("bin/ngspice");
    assert!(tool.is_file(), "missing ngspice at {}", tool.display());
    let pdk = Gf180Pdk::locate().expect("pinned GF180MCU PDK");
    let header = format!(
        ".include {}\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib {} typical\n",
        pdk.design.display(),
        pdk.models.display()
    );
    let mut jobs = Vec::new();
    for (k, m) in macros.iter().enumerate() {
        let build = &m.build;
        build.verdict().unwrap();
        for v in &m.vectors {
            let out = build.net.simulate(v).unwrap();
            for (seed, want, reverse) in [(v, &out, false), (&out, v, true)] {
                let job = Job {
                    build,
                    text: if m.star {
                        &build.sim_spice
                    } else {
                        &build.spice
                    },
                    seed: seed.clone(),
                    want: want.clone(),
                    reverse,
                };
                jobs.push((k, job));
            }
        }
    }
    let next = AtomicUsize::new(0);
    let results = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some((k, job)) = jobs.get(at) else { break };
                    let got = ngspice::sized(RUN_BYTES, || simulate(job, &tool, &header));
                    results.lock().unwrap().insert(at, (*k, job, got));
                }
            }));
        }
    });
    let results = results.into_inner().unwrap();
    assert_eq!(results.len(), jobs.len());
    let mut span: BTreeMap<(usize, bool), (f64, f64, usize)> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut runs = vec![Vec::new(); macros.len()];
    for (k, job, got) in results.values() {
        let name = job.build.net.name.as_str();
        match got {
            Ok(eta) if *eta >= MIN_RECOVERY => {
                let e = span.entry((*k, job.reverse)).or_insert((1.0, 0.0, 0));
                *e = (e.0.min(*eta), e.1.max(*eta), e.2 + 1);
                runs[*k].push(*eta);
            }
            other => failures.push(format!("{name} {:?} -> {other:?}", job.seed)),
        }
    }
    for ((k, reverse), (lo, hi, n)) in &span {
        let way = if *reverse { "reverse" } else { "forward" };
        let (net, star) = (&macros[*k].build.net, macros[*k].star);
        println!(
            "LIVE_SILICON {} w={} star={star} {way}: {n} vectors, recovery {:.2}%..{:.2}%",
            net.name,
            net.width,
            lo * 100.0,
            hi * 100.0
        );
    }
    assert!(failures.is_empty(), "{failures:#?}");
    let pairs = |r: &Vec<f64>| r.as_chunks().0.to_vec();
    runs.iter().map(pairs).collect()
}

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn klayout() -> PathBuf {
    let names = ["bin/klayout", "bin/klayout-batch"];
    let found = names
        .map(|n| tools_dir().join(n))
        .into_iter()
        .find(|p| p.is_file());
    found.unwrap_or_else(|| panic!("missing {names:?} in {}", tools_dir().display()))
}

fn deck(path: &str) -> PathBuf {
    let file = tools_dir().join("pdk/gf180mcuD").join(path);
    assert!(file.is_file(), "missing {}", file.display());
    file
}

fn run_deck(rules: &Path, top: &str, set: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(klayout());
    cmd.args(["-b", "-r"]).arg(rules);
    let stack = [
        ("topcell", top),
        ("metal_level", "5LM"),
        ("metal_top", "9K"),
        ("mim_option", "B"),
        ("run_mode", "flat"),
        ("thr", "2"),
    ];
    for (key, value) in stack.iter().chain(set) {
        cmd.arg("-rd").arg(format!("{key}={value}"));
    }
    let out = cmd.output().unwrap();
    let log = [out.stdout, out.stderr].concat();
    let log = String::from_utf8_lossy(&log).into_owned();
    assert!(out.status.success(), "{top}: KLayout failed\n{log}");
    log
}

fn for_each_macro(tag: &str, macros: &[Macro], check: impl Fn(&SiliconBuild, &Path) + Sync) {
    let dir = Scratch::new(tag);
    std::thread::scope(|s| {
        for (k, m) in macros.iter().enumerate() {
            let (dir, check) = (dir.0.join(k.to_string()), &check);
            s.spawn(recant_meter::carry(move || {
                m.build.write_to(&dir).unwrap();
                check(&m.build, &dir);
            }));
        }
    });
}

/// Require zero violations from the unmodified foundry DRC deck.
pub fn check_drc(macros: &[Macro]) {
    let rules = deck("drc/gf180mcu.drc");
    for_each_macro("drc", macros, |build, dir| {
        let name = &build.net.name;
        let (gds, report) = (dir.join(format!("{name}.gds")), dir.join(name));
        let set = [
            ("input", gds.to_str().unwrap()),
            ("report", report.to_str().unwrap()),
            ("conn_drc", "true"),
        ];
        run_deck(&rules, name, &set);
        let text = std::fs::read_to_string(&report).unwrap();
        let rules = text.matches("<category>\n").count();
        let found = text.matches("<item>").count();
        println!("FOUNDRY_DRC {name}: {found} violations, {rules} rule categories");
        assert!(rules >= MIN_DRC_RULES, "{name}: only {rules} rules ran");
        assert_eq!(found, 0, "{name}");
    });
}

fn foundry_lvs(rules: &Path, build: &SiliconBuild, dir: &Path, view: &str) -> (bool, [usize; 3]) {
    let name = &build.net.name;
    let file = |ext: &str| dir.join(format!("{name}.{ext}")).display().to_string();
    let tag = rules.file_stem().unwrap().to_str().unwrap();
    let (db, cir) = (format!("{tag}.{view}.lvsdb"), format!("{tag}.{view}.cir"));
    let set = [
        ("input", file("gds")),
        ("schematic", file(view)),
        ("report", file(&db)),
        ("target_netlist", file(&cir)),
        ("mim_cap", "2".into()),
        ("poly_res", "1K".into()),
        ("schematic_simplify", "true".into()),
    ];
    let set: Vec<(&str, &str)> = set.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let log = run_deck(rules, name, &set);
    let matched = log.contains("Congratulations! Netlists match.");
    assert_ne!(
        matched,
        log.contains("Netlists don't match"),
        "{name}: {log}"
    );
    let netlist = std::fs::read_to_string(file(&cir)).unwrap();
    let count = |c: char| netlist.lines().filter(|l| l.starts_with(c)).count();
    let report = std::fs::read_to_string(file(&db)).unwrap();
    (
        matched,
        [
            count('M'),
            count('C'),
            report.matches("ust-connect").count(),
        ],
    )
}

/// Require a match from the unmodified foundry LVS deck, and prove the drawn
/// ballast ties with only its two plate-connectivity lines corrected.
pub fn check_lvs(macros: &[Macro]) {
    let official = deck("lvs/gf180mcu.lvs");
    let text = std::fs::read_to_string(&official).unwrap();
    let over_mim = "metal5_ncap     = metal5.not(mimtm_virtual)";
    let bottom = "  connect(topmin1_metal,mimtm_virtual)\n";
    assert_eq!(
        (text.matches(over_mim).count(), text.matches(bottom).count()),
        (1, 1)
    );
    let tied = text.replace(over_mim, "metal5_ncap     = metal5").replace(
        bottom,
        &format!("{bottom}  connect(metal4_ncap,mimtm_virtual)\n"),
    );
    for_each_macro("lvs", macros, |build, dir| {
        let name = &build.net.name;
        let fets = build.check.transistors;
        let (matched, counts) = foundry_lvs(&official, build, dir, "lvs.spice");
        println!("FOUNDRY_LVS {name}: match={matched} [transistors, MIM, must-connect]={counts:?}");
        assert!(matched, "{name}");
        assert_eq!(counts, [fets, 8, 0], "{name}");

        let ties = dir.join(format!("{name}_ties.lvs"));
        std::fs::write(&ties, &tied).unwrap();
        let (matched, counts) = foundry_lvs(&ties, build, dir, "lvs-tied.spice");
        println!(
            "FOUNDRY_LVS_TIES {name}: match={matched} [transistors, MIM pairs, must-connect]={counts:?}"
        );
        assert!(matched, "{name}");
        assert_eq!(counts, [fets, 4, 0], "{name}");

        let wrong = build.lvs_reference_tied.replace("_p1 p1 vss", "_p1 p2 vss");
        std::fs::write(dir.join(format!("{name}.wrong.spice")), wrong).unwrap();
        assert!(!foundry_lvs(&ties, build, dir, "wrong.spice").0, "{name}");
        let (matched, _) = foundry_lvs(&official, build, dir, "lvs-tied.spice");
        assert!(
            !matched,
            "{name}: the deck now connects MIM plates; use the tied reference"
        );
    });
}
