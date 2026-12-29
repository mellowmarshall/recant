use crate::{Result, Run, circuit::Circuit};
use std::{fmt::Write, fs, path::Path, process::Command, time::Instant};

fn oscillator(c: &Circuit, text: &mut String, saved: &mut Vec<String>) {
    let t = c.tank.as_ref().unwrap();
    let v = c.vdd;
    let (z, l, g, lock) = (t.z, t.loss, t.gain, t.lock);
    writeln!(text, "Vbat bat 0 {v}\nVmid mid 0 {}", v / 2.).unwrap();
    saved.extend(["i(vbat)".into(), "i(vmid)".into()]);
    for k in 0..4 {
        let prev = (k + 3) % 4;
        let x = format!("v(p{k},mid)");
        let y = format!("({z}*i(L{k}))");
        let drive = format!(
            "(({l}+{g}*(1-({x}*{x}+{y}*{y})/{}))*{x}+{lock}*({z}*i(L{prev})-{x}))/{z}",
            t.amp * t.amp
        );
        writeln!(text,"Cpad{k} p{k} 0 {} ic={}\nL{k} p{k} z{k} {} ic={}\nRcoil{k} z{k} mid {}\nBpilot{k} cmd{k} 0 V={drive}\nBhigh{k} bat p{k} I=max(0,v(cmd{k}))\nBlow{k} p{k} 0 I=max(0,-v(cmd{k}))",t.c,c.initial[4+k],t.l,c.initial[8+k]/z,l*z).unwrap();
        saved.extend([format!("i(l{k})"), format!("v(cmd{k})")]);
    }
}

pub fn channel(i: usize, asap: bool) -> String {
    if asap {
        format!("@n0_{i}[ids]")
    } else {
        format!("@m0_{i}[id]")
    }
}

pub fn sensed_nodes(c: &Circuit) -> std::collections::BTreeSet<usize> {
    c.mos
        .iter()
        .flat_map(|m| m.nodes.into_iter().chain([m.body]))
        .filter(|&i| i != 0)
        .collect()
}

fn deck(o: &Run) -> String {
    let c = &o.cell;
    let asap = o.kind == "asap7";
    let root = o.root.display();
    let corner = o.corner.unwrap_or(crate::corners::TT);
    let section = corner.section;
    let temp = corner.temp;
    let audit = o.corner.is_some();
    let header = if asap {
        format!(".include {root}/asap7_tt_osdi.lib")
    } else {
        format!(
            ".include {root}/design.ngspice\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib {root}/sm141064.ngspice {section}"
        )
    };
    let v = c.vdd;
    let a = 0.055 / c.hz;
    let b = 0.065 / c.hz;
    let mut text = format!(
        "* four phase PSS reference\n{header}\n.temp {temp}\n.option klu method=trap maxord=2 gmin=1e-14 reltol=2e-5 abstol=1e-14 itl4=120\nVcore vdd 0 {v}\nVld ld 0 PWL(0 {v} {a:e} {v} {b:e} 0)\nVldb ldb 0 PWL(0 0 {a:e} 0 {b:e} {v})\n"
    );
    let mut saved: Vec<_> = ["i(vcore)", "i(vld)", "i(vldb)", "v(ld)", "v(ldb)"]
        .map(String::from)
        .to_vec();
    if c.shifted {
        writeln!(text, "Vret vclamp 0 {}", c.low).unwrap();
        saved.push("i(vret)".into());
    }
    if c.tank.is_some() {
        oscillator(c, &mut text, &mut saved);
    }
    for k in 0..4 {
        if c.tank.is_none() {
            c.drive(&mut text, k);
            saved.push(format!("i(vp{k})"));
        }
        writeln!(
            text,
            "Rtree{k} p{k} tap{k} {}\nVtap{k} tap{k} s{k} 0",
            c.r[k]
        )
        .unwrap();
        saved.extend([
            format!("v(p{k})"),
            format!("v(s{k})"),
            format!("i(vtap{k})"),
        ]);
    }
    let mult = if o.expanded || asap { 1 } else { c.copies };
    let suffix = if mult == 1 {
        String::new()
    } else {
        format!(" m={mult}")
    };
    let prefix = if asap { 'N' } else { 'M' };
    for copy in 0..c.copies / mult {
        let net = |i: usize| {
            if i < 16 {
                c.names[i].clone()
            } else {
                format!("{}_{copy}", c.names[i])
            }
        };
        for &i in &c.memory {
            writeln!(text, ".ic v({})={}", net(i), c.initial[i]).unwrap();
        }
        let terminal = |j| {
            if audit && j != 0 {
                format!("term{j}")
            } else {
                net(j)
            }
        };
        if audit {
            for j in sensed_nodes(c) {
                writeln!(text, "Vsense{j} {} {} 0", net(j), terminal(j)).unwrap();
                saved.push(format!("i(vsense{j})"));
            }
        }
        for (i, m) in c.mos.iter().enumerate() {
            let [g, d, s] = m.nodes.map(terminal);
            writeln!(
                text,
                "{prefix}{copy}_{i} {d} {g} {s} {} {}{suffix}",
                terminal(m.body),
                c.models[m.model]
            )
            .unwrap();
            if copy == 0 {
                saved.push(channel(i, asap));
                if audit {
                    saved.extend([format!("@m0_{i}[ibd]"), format!("@m0_{i}[ibs]")]);
                }
            }
        }
        for (i, &(a, b, cap)) in c.caps.iter().enumerate() {
            if audit {
                saved.push(format!("@c0_{i}[i]"));
            }
            writeln!(
                text,
                "C{copy}_{i} {} {} {:e}",
                net(a),
                net(b),
                cap * mult as f64
            )
            .unwrap();
        }
        if copy == 0 {
            saved.extend((16..c.names.len()).map(|i| format!("v({})", net(i))));
        } else {
            for bit in &c.bits {
                saved.extend(bit.pair.map(|i| format!("v({})", net(i))));
            }
        }
    }
    text.push_str(".control\n");
    if asap {
        writeln!(text, "pre_osdi {root}/bsimcmg.osdi").unwrap();
    }
    text.push_str("set noaskquit\nset num_threads=1\nset filetype=binary\n");
    for chunk in saved.chunks(256) {
        writeln!(text, "save {}", chunk.join(" ")).unwrap();
    }
    let dt = 1. / (o.steps as f64 * c.hz);
    let stop = o.cycles as f64 / c.hz;
    let uic = if c.tank.is_some() { " uic" } else { "" };
    writeln!(
        text,
        "tran {dt:e} {stop:e} 0 {dt:e}{uic}\nwrite out.raw all\nquit\n.endc\n.end"
    )
    .unwrap();
    text
}

fn ngspice(root: &Path) -> Command {
    let mut cmd = Command::new(root.join("ngspice"));
    cmd.env("OMP_NUM_THREADS", "1").env("OMP_THREAD_LIMIT", "1");
    cmd
}

fn verify(root: &Path, asap: bool) -> Result<()> {
    let version = ngspice(root)
        .arg("--version")
        .output()
        .map_err(|e| format!("ngspice: {e}"))?;
    if !version.status.success()
        || !String::from_utf8_lossy(&version.stdout).contains("ngspice-45.2 ")
    {
        return Err("requires ngspice 45.2".into());
    }
    let pins = if asap {
        [
            (
                "asap7_tt_osdi.lib",
                "7ab775f2f3ad75cca3b2a70e2e44f3c29d85b239ed602175cbe6652e6d6fb70d",
            ),
            (
                "bsimcmg.osdi",
                "ff11b553b291fa4e2483dd3adaa559b54daf70451d3afeb4f6effbfad77db527",
            ),
        ]
    } else {
        [
            (
                "design.ngspice",
                "8d9721a5bf8f079d3fddbd03339af9a0c84d4feb06db8e06465fbd02c7500508",
            ),
            (
                "sm141064.ngspice",
                "73fc67d38747d95ce03f3c2ba5f0a25c98f56a293363a9df4c971a3a28a3dcda",
            ),
        ]
    };
    for (name, pin) in pins {
        let out = Command::new("sha256sum")
            .arg(root.join(name))
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() || !out.stdout.starts_with(pin.as_bytes()) {
            return Err(format!("wrong model {name}"));
        }
    }
    Ok(())
}

pub fn simulate(o: &Run) -> Result<(Vec<u8>, f64)> {
    verify(&o.root, o.kind == "asap7")?;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let run = o.root.join(format!(
        "reference-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&run).map_err(|e| e.to_string())?;
    fs::write(run.join("run.cir"), deck(o)).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let out = ngspice(&o.root)
        .args(["-n", "-b", "run.cir"])
        .current_dir(&run)
        .output()
        .map_err(|e| e.to_string())?;
    let seconds = start.elapsed().as_secs_f64();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_ascii_lowercase();
    if !out.status.success()
        || [
            "error:",
            "aborted",
            "singular matrix",
            "no such vector",
            "failed",
            "too small",
        ]
        .iter()
        .any(|s| log.contains(s))
    {
        return Err(format!(
            "SPICE failed in {}: {}",
            run.display(),
            log.chars()
                .rev()
                .take(600)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        ));
    }
    let raw = fs::read(run.join("out.raw")).map_err(|e| format!("in {}: {e}", run.display()))?;
    fs::remove_file(run.join("out.raw")).map_err(|e| e.to_string())?;
    fs::remove_file(run.join("run.cir")).map_err(|e| e.to_string())?;
    fs::remove_dir(run).map_err(|e| e.to_string())?;
    Ok((raw, seconds))
}
