use recant_cgen::spatial::emit_spatial;
use recant_mir::spatial::*;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub fn compilers() -> Vec<&'static str> {
    let mut tools = vec!["cc"];
    if Command::new("clang").arg("--version").output().is_ok() {
        tools.push("clang");
    }
    tools
}

pub const LEVELS: [&str; 3] = ["-O0", "-O2", "-O3"];

pub struct Native(PathBuf);

impl Drop for Native {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Native {
    pub fn compile(p: &SpatialProgram, compiler: &str, flags: &[&str]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("spatial-{}-{serial}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let binary = Self(dir);
        fs::write(binary.0.join("net.c"), emit_spatial(p).unwrap()).unwrap();
        let out = Command::new(compiler)
            .current_dir(&binary.0)
            .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wpedantic"])
            .args(flags)
            .args(["net.c", "-o", "net"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{compiler} {flags:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        binary
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(self.0.join("net"))
            .args(args)
            .output()
            .unwrap()
    }

    pub fn success(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{args:?} {out:?}"
        );
        String::from_utf8(out.stdout).unwrap().trim_end().into()
    }

    pub fn rejects(&self, args: &[&str], error: &str) {
        let mut child = Command::new(self.0.join("net"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("native error path stalled for {args:?}");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?} {out:?}");
        assert!(out.stdout.is_empty(), "{args:?} {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(error),
            "{args:?} {out:?}"
        );
    }
}

pub fn policy_name(policy: SchedulePolicy) -> &'static str {
    match policy {
        SchedulePolicy::RoundRobin => "round_robin",
        SchedulePolicy::ProducerFirst => "producer_first",
        SchedulePolicy::ConsumerFirst => "consumer_first",
        SchedulePolicy::ClockDriven => "clock_driven",
    }
}

fn words(iter: impl IntoIterator<Item = u32>) -> String {
    iter.into_iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

pub fn input(state: &SpatialState) -> String {
    state
        .registers
        .iter()
        .filter(|(_, regs)| !regs.is_empty())
        .map(|(k, regs)| format!("r{}:{}", k.0, words(regs.iter().copied())))
        .collect::<Vec<_>>()
        .join(";")
}

/// Reconstruct global receipt order from MIR's issue order and per-link logs.
fn receipts(p: &SpatialProgram, run: &Execution) -> String {
    let mut traces: BTreeMap<_, _> = p
        .regions
        .iter()
        .map(|body| (body.region, body.ops.iter()))
        .collect();
    let mut logs: BTreeMap<_, _> = run
        .committed
        .iter()
        .map(|(id, log)| (*id, log.iter()))
        .collect();
    let mut items = Vec::new();
    for id in &run.schedule {
        if let ChannelOp::Commit { channel } = traces.get_mut(id).unwrap().next().unwrap() {
            let word = logs.get_mut(channel).unwrap().next().unwrap();
            items.push(format!(r#"{{"channel_id":{},"word":{word}}}"#, channel.0));
        }
    }
    items.join(",")
}

/// Build an independent byte-for-byte oracle for the entire native report.
pub fn expected(p: &SpatialProgram, run: &Execution) -> String {
    let mut out = String::from(r#"{"regions":["#);
    for (i, body) in p.regions.iter().enumerate() {
        let r = p
            .topology
            .regions
            .iter()
            .find(|r| r.id == body.region)
            .unwrap();
        if i != 0 {
            out.push(',');
        }
        write!(
            out,
            r#"{{"id":{},"name":{:?},"arch":"{}","clock_period_ps":{},"registers":[{}]}}"#,
            r.id.0,
            r.name,
            r.arch.name(),
            r.clock_period_ps,
            words(run.state.registers[&r.id].iter().copied())
        )
        .unwrap();
    }
    out.push_str(r#"],"channels":["#);
    for (i, (id, queue)) in run.state.channels.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        let ch = p.topology.channels.iter().find(|ch| ch.id == *id).unwrap();
        write!(out, r#"{{"id":{},"name":{:?},"src":{},"dst":{},"capacity":{},"queue":[{}],"transfers":[{}]}}"#,
            id.0, ch.name, ch.src.0, ch.dst.0, ch.capacity, words(queue.iter().copied()),
            words(run.transfers.get(id).into_iter().flatten().copied())).unwrap();
    }
    write!(
        out,
        r#"],"commits":[{}],"steps":{},"transfers":{},"schedule":[{}],"cost":{}}}"#,
        receipts(p, run),
        run.schedule.len(),
        run.transfers.values().map(Vec::len).sum::<usize>(),
        words(run.schedule.iter().map(|id| id.0)),
        cost::report(p).unwrap().to_json()
    )
    .unwrap();
    out
}

pub fn verify(bin: &Native, p: &SpatialProgram, start: &SpatialState) -> usize {
    let seed = input(start);
    let mut pairs = 0;
    for policy in SchedulePolicy::ALL {
        let name = policy_name(policy);
        let run = exec_forward(p, start, policy).unwrap();
        let forward = expected(p, &run);
        assert_eq!(
            bin.success(&["--json", "--policy", name, "--input", &seed]),
            forward
        );
        if !run.committed.is_empty() {
            assert!(matches!(
                exec_backward(p, &run.state, policy),
                Err(SpatialError::IrreversibleCommit(_))
            ));
            bin.rejects(&["--backward", "--policy", name], "Commit");
            bin.rejects(&["--roundtrip", "--policy", name], "Commit");
            continue;
        }
        let end = input(&run.state);
        for inverse in SchedulePolicy::ALL {
            let back = policy_name(inverse);
            let undo = exec_backward(p, &run.state, inverse).unwrap();
            assert_eq!(&undo.state, start);
            let backward = expected(p, &undo);
            if policy == inverse {
                assert_eq!(
                    bin.success(&["--json", "--backward", "--input", &end, "--policy", back]),
                    backward
                );
            }
            let roundtrip = bin.success(&[
                "--json",
                "--roundtrip",
                "--input",
                &seed,
                "--policy",
                name,
                "--backward-policy",
                back,
            ]);
            assert_eq!(
                roundtrip,
                format!(r#"{{"forward":{forward},"backward":{backward},"restored":true}}"#)
            );
            pairs += 1;
        }
    }
    pairs
}

pub const ISSUE_POLICIES: [&str; 4] = [
    "round_robin",
    "reverse_round_robin",
    "highest_channel",
    "drain_consumer",
];

/// The extra issue orders have no MIR enum variants. Compare their complete
/// state and transfer logs with the round-robin witness, allowing interleaving.
pub fn verify_issue_pairs(bin: &Native, p: &SpatialProgram, start: &SpatialState) -> usize {
    let seed = input(start);
    let run = exec_forward(p, start, SchedulePolicy::RoundRobin).unwrap();
    let undo = exec_backward(p, &run.state, SchedulePolicy::RoundRobin).unwrap();
    let state = |s: &str| {
        let mut parts = s.split(r#""schedule":["#);
        let mut out = parts.next().unwrap().to_string();
        for part in parts {
            let (order, rest) = part.split_once(']').unwrap();
            assert_eq!(order.split(',').count(), run.schedule.len());
            out.push_str(rest);
        }
        out
    };
    let oracle = state(&format!(
        r#"{{"forward":{},"backward":{},"restored":true}}"#,
        expected(p, &run),
        expected(p, &undo)
    ));
    let mut pairs = 0;
    for fwd in ISSUE_POLICIES {
        for back in ISSUE_POLICIES {
            let actual = bin.success(&[
                "--json",
                "--roundtrip",
                "--input",
                &seed,
                "--policy",
                fwd,
                "--backward-policy",
                back,
            ]);
            assert_eq!(state(&actual), oracle, "{fwd} / {back}");
            pairs += 1;
        }
    }
    pairs
}
