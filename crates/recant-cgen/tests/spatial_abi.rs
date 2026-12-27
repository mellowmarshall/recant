#![doc = "Live shared-library differential tests against spatial MIR."]

#[path = "../examples/spatial/fixtures.rs"]
mod fixtures;

use fixtures::*;
use recant_cgen::spatial_abi::{emit_spatial_abi, spec::AbiError};
use recant_mir::spatial::{SchedulePolicy::RoundRobin, *};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Directory {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("spatial-abi-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, cmd: &mut Command) {
        let out = cmd.current_dir(&self.0).output().unwrap();
        assert!(
            out.status.success(),
            "{cmd:?} {}\n{}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn build(p: &SpatialProgram) -> Self {
        let dir = Self::new();
        let abi = emit_spatial_abi(p, "net").unwrap();
        let host = include_str!("spatial_abi/host.c");
        for (path, contents) in [
            ("net.c", abi.source.as_str()),
            ("net.h", &abi.header),
            ("net.hpp", &abi.cpp),
            ("net.py", &abi.python),
            ("host.c", host),
            ("host.cpp", host),
            ("hosts.py", include_str!("spatial_abi/hosts.py")),
        ] {
            fs::write(dir.0.join(path), contents).unwrap();
        }
        let flags = ["-Wall", "-Wextra", "-Werror", "-Wpedantic", "-pthread"];
        let library = if cfg!(target_os = "macos") {
            "libnet.dylib"
        } else {
            "libnet.so"
        };
        dir.run(
            Command::new("cc")
                .args(["-shared", "-fPIC", "-O2", "-std=c11"])
                .args(flags)
                .args(["net.c", "-o", library]),
        );
        let link = ["-L.", "-lnet", "-Wl,-rpath,.", "-o"];
        dir.run(
            Command::new("cc")
                .arg("-std=c11")
                .args(flags)
                .arg("host.c")
                .args(link)
                .arg("c_host"),
        );
        if let Some(cxx) = ["c++", "g++"]
            .into_iter()
            .find(|cc| Command::new(cc).arg("--version").output().is_ok())
        {
            dir.run(
                Command::new(cxx)
                    .arg("-std=c++20")
                    .args(flags)
                    .arg("host.cpp")
                    .args(link)
                    .arg("cpp_host"),
            );
        }
        dir
    }
}

fn flatten(p: &SpatialProgram, s: &SpatialState) -> (Vec<u32>, Vec<u32>, Vec<usize>) {
    let regs = p
        .regions
        .iter()
        .flat_map(|r| s.registers[&r.region].iter().copied())
        .collect();
    let mut queues = Vec::new();
    let mut lengths = Vec::new();
    for (id, q) in &s.channels {
        let cap = p
            .topology
            .channels
            .iter()
            .find(|c| c.id == *id)
            .unwrap()
            .capacity;
        lengths.push(q.len());
        let end = queues.len() + cap;
        queues.extend(q);
        queues.resize(end, 0);
    }
    (regs, queues, lengths)
}

fn witness(p: &SpatialProgram, s: &SpatialState, mode: u8) -> String {
    let result = match mode {
        0 => exec_forward(p, s, RoundRobin),
        1 => exec_backward(p, s, RoundRobin),
        2 => p
            .invert()
            .and_then(|_| exec_forward(p, s, RoundRobin))
            .and_then(|run| exec_backward(p, &run.state, RoundRobin)),
        _ => unreachable!(),
    };
    let (regs, queue, lengths) = flatten(p, s);
    let input = format!("{regs:?},{queue:?},{lengths:?}");
    match result {
        Err(error) => {
            let code = match error {
                SpatialError::CapacityExceeded(_) => 2,
                SpatialError::IrreversibleCommit(_) => 3,
                SpatialError::Deadlock => 4,
                SpatialError::NonZeroTarget(..) => 5,
                SpatialError::WordTooWide(..) => 6,
                other => panic!("{other}"),
            };
            format!("[{mode},{code},{input},{regs:?},{queue:?},[],[]]")
        }
        Ok(run) => {
            if mode == 2 {
                assert_eq!(&run.state, s);
            }
            let (out, resident, _) = flatten(p, &run.state);
            let receipts: Vec<_> = run
                .committed
                .iter()
                .flat_map(|(id, values)| values.iter().flat_map(move |&word| [id.0, word]))
                .collect();
            let count = run.transfers.values().map(Vec::len).sum::<usize>();
            let cost = cost::report(p).unwrap();
            let totals = format!(
                "[{},{},{},{},{},{},{:?}]",
                if mode == 1 { 0 } else { count },
                if mode == 0 { 0 } else { count },
                receipts.len() / 2,
                cost.total_words,
                cost.total_conversions,
                cost.total_latency_ps,
                cost.total_pj
            );
            format!("[{mode},0,{input},{out:?},{resident:?},{receipts:?},{totals}]")
        }
    }
}

fn verify(p: &SpatialProgram, starts: &[SpatialState], concurrent: bool) {
    let dir = Directory::build(p);
    let mut cases = Vec::new();
    for start in starts {
        cases.push(witness(p, start, 0));
        let end = exec_forward(p, start, RoundRobin)
            .map(|run| run.state)
            .unwrap_or_else(|_| start.clone());
        cases.push(witness(p, &end, 1));
        cases.push(witness(p, start, 2));
    }
    let mut links: Vec<_> = p.topology.channels.iter().collect();
    links.sort_by_key(|c| c.id);
    let counts: Vec<_> = p
        .regions
        .iter()
        .map(|r| {
            p.topology
                .regions
                .iter()
                .find(|spec| spec.id == r.region)
                .unwrap()
                .local_words
        })
        .collect();
    let receipts = p
        .regions
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, ChannelOp::Commit { .. }))
        .count();
    let json = format!(
        concat!(
            r#"{{"metadata":{{"abi_version":1,"has_commit":{},"region_count":{},"channel_count":{},"#,
            r#""register_count":{},"queue_capacity":{},"receipt_count":{},"step_count":{},"#,
            r#""region_ids":{:?},"channel_ids":{:?},"word_bits":{:?},"register_counts":{:?},"#,
            r#""channel_capacities":{:?}}},"concurrent":{},"cases":[{}]}}"#
        ),
        receipts > 0,
        p.regions.len(),
        links.len(),
        counts.iter().sum::<usize>(),
        links.iter().map(|c| c.capacity).sum::<usize>(),
        receipts,
        p.regions.iter().map(|r| r.ops.len()).sum::<usize>(),
        p.regions.iter().map(|r| r.region.0).collect::<Vec<_>>(),
        links.iter().map(|c| c.id.0).collect::<Vec<_>>(),
        links.iter().map(|c| c.word_bits).collect::<Vec<_>>(),
        counts,
        links.iter().map(|c| c.capacity).collect::<Vec<_>>(),
        concurrent,
        cases.join(",")
    );
    fs::write(dir.0.join("witness.json"), json).unwrap();
    dir.run(Command::new("python3").args(["-B", "hosts.py"]));
}

#[test]
fn canonical_hosts() {
    for (name, p) in suite() {
        verify(&p, &[initial(&p)], name == "linear");
    }
}

#[test]
fn empty_queues_and_register_files() {
    let empty = SpatialProgram::default();
    verify(&empty, &[SpatialState::default()], false);
    let unused = linear(2, 0);
    verify(&unused, &[initial(&unused)], false);
    let mut local = unused;
    local.topology.channels.clear();
    local.topology.regions[1].local_words = 1;
    local.regions[0]
        .ops
        .push(ChannelOp::AddImm { reg: 0, imm: 1 });
    verify(&local, &[initial(&local)], false);
}

#[test]
fn commits_in_channel_order_with_resident_words() {
    let mut p = diamond();
    let sink = &mut p.regions[3];
    sink.allows_horizon = true;
    sink.ops.pop();
    for op in &mut sink.ops {
        let ChannelOp::Recv { channel, .. } = *op else {
            unreachable!()
        };
        *op = ChannelOp::Commit { channel };
    }
    let mut state = initial(&p);
    state.channels.insert(ChannelId(8), [u32::MAX].into());
    state.channels.insert(ChannelId(0), [0].into());
    verify(&p, &[initial(&p), state], false);
}

#[test]
fn resident_wrap_and_inverse_first() {
    let p = linear(3, 7);
    let starts: Vec<_> = [vec![1], vec![0, 2], vec![7, 0, 9], vec![1, 2, 3, 4]]
        .into_iter()
        .map(|q| {
            let mut s = initial(&p);
            s.channels.insert(AB, q.into());
            s
        })
        .collect();
    verify(&p, &starts, false);
    let end = exec_forward(&p, &starts[1], RoundRobin).unwrap().state;
    verify(&p.invert().unwrap(), &[end], false);
}

#[test]
fn narrow_and_zero_target() {
    let mut p = linear(2, 2);
    p.topology.channels[0].word_bits = 8;
    let states: Vec<_> = [
        (255, 0, 0),
        (256, 0, 0),
        (0, 256, 0),
        (0, 0, 256),
        (1, 1, 0),
    ]
    .into_iter()
    .map(|(a, b, q)| {
        let mut s = SpatialState::zeroed(&p.topology).unwrap();
        s.registers.insert(A, vec![0, a]);
        s.registers.insert(B, vec![0, b]);
        s.channels.insert(AB, [q].into());
        s
    })
    .collect();
    verify(&p, &states, false);
}

#[test]
fn full_feedback_is_deadlocked() {
    let mut p = linear(1, 1);
    let ba = ChannelId(4);
    p.topology
        .channels
        .push(channel(ba, B, A, LinkKind::SerDes));
    p.regions[0].ops.push(recv(ba, 0));
    p.regions[1].ops.insert(0, send(ba, 0));
    let mut full = initial(&p);
    for q in full.channels.values_mut() {
        q.push_back(1);
    }
    assert_eq!(
        exec_forward(&p, &full, RoundRobin),
        Err(SpatialError::Deadlock)
    );
    verify(&p, &[initial(&p), full], false);
}

#[test]
fn invalid_prefix_program_or_layout() {
    let mut p = linear(1, 1);
    for prefix in [
        "", "a-b", "2c", "a;b", "a b", "λ", "x\n", "../x", "class", "if", "co_await", "_Atomic",
        "restrict", "False", "lambda", "async", "def", "from",
    ] {
        assert_eq!(
            emit_spatial_abi(&p, prefix),
            Err(AbiError::Prefix),
            "{prefix:?}"
        );
    }
    for name in ["A", "a0", "_pipe_17", "class2"] {
        assert!(emit_spatial_abi(&p, name).is_ok());
    }
    p.topology.channels[0].capacity = usize::MAX;
    assert_eq!(emit_spatial_abi(&p, "net"), Err(AbiError::Overflow));
    p.topology.channels[0].capacity = 1;
    p.topology.regions[1].local_words = isize::MAX as usize / size_of::<u32>() + 1;
    assert_eq!(emit_spatial_abi(&p, "net"), Err(AbiError::Overflow));
    p.topology.regions[1].local_words = usize::MAX / 2;
    assert_eq!(emit_spatial_abi(&p, "net"), Err(AbiError::Overflow));
    p.topology.channels[0].dst = A;
    assert!(matches!(
        emit_spatial_abi(&p, "net"),
        Err(AbiError::Program(_))
    ));
}

#[test]
fn deterministic_bundle() {
    let generate = || {
        let dir = Directory::new();
        let out = Command::new("cargo")
            .args([
                "run",
                "--locked",
                "-p",
                "recant-cgen",
                "--example",
                "spatial_abi_bundle",
                "--",
            ])
            .arg(&dir.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        dir.run(Command::new("python3").args(["-c",
            "import json; m=json.load(open('manifest.json')); assert m['edition']=='2028' and len(m['programs'])==4"]));
        let mut files: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|f| {
                let f = f.unwrap();
                (f.file_name(), fs::read(f.path()).unwrap())
            })
            .collect();
        files.sort();
        assert_eq!(files.len(), 17);
        files
    };
    assert_eq!(generate(), generate());
}
