use super::kernels::{KERNELS, Kernel};
use super::{CASES, Measurement, Report, SAMPLES, Timing, WARMUP};
use std::path::{Path, PathBuf};
use std::prelude::v1::*;
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, format, fs, io};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("recant-native-{}-{id}", process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn checked(cmd: &mut Command) -> io::Result<String> {
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "{cmd:?} exited with {}\n{}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        )));
    }
    String::from_utf8(out.stdout).map_err(io::Error::other)
}

/// Use the workspace driver to keep compiler dependencies out of the bare-metal crate.
/// Cargo checks freshness even when a previous benchmark built the driver.
fn emit(kernel: &Kernel) -> io::Result<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    checked(
        Command::new("cargo")
            .current_dir(root)
            .args([
                "run",
                "--quiet",
                "--locked",
                "-p",
                "recant-cli",
                "--bin",
                "recant",
                "--",
                "build",
            ])
            .arg(root.join("src/native_bench").join(kernel.source))
            .args(["--emit", "c"]),
    )
}

fn measure(emitted: &str, reference: &str, iterations: u32) -> io::Result<[f64; 4]> {
    let dir = TempDir::new()?;
    let driver = include_str!("driver.c");
    let unit = format!(
        "#define main recant_cli_main\n{emitted}\n#undef main\n{reference}\n\
         #define CASES {CASES}u\n#define SAMPLES {SAMPLES}u\n\
         #define WARMUP {WARMUP}u\n#define ITERATIONS {iterations}u\n{driver}"
    );
    fs::write(dir.0.join("driver.c"), unit)?;
    fs::write(dir.0.join("timer.c"), include_str!("timer.c"))?;
    checked(
        Command::new("cc")
            .current_dir(&dir.0)
            .args(["-O3", "-std=c99", "driver.c", "timer.c", "-o", "bench"]),
    )?;
    let output = checked(&mut Command::new(dir.0.join("bench")))?;
    let mut times = [[0_u64; SAMPLES]; 4];
    let mut lines = output.lines();
    for round in 0..SAMPLES {
        for row in &mut times {
            row[round] = lines
                .next()
                .and_then(|s| s.parse().ok())
                .filter(|&n| n > 0)
                .ok_or_else(|| io::Error::other("missing or invalid time"))?;
        }
    }
    if lines.next().is_some() {
        return Err(io::Error::other("unexpected timing output"));
    }
    Ok(times.map(|mut row| {
        row.sort_unstable();
        row[SAMPLES / 2] as f64 / f64::from(iterations)
    }))
}

pub(super) fn run(iterations: u32) -> io::Result<Report> {
    if iterations == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "zero iterations",
        ));
    }
    let compiler = checked(Command::new("cc").arg("--version"))?
        .lines()
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| io::Error::other("missing compiler version"))?
        .to_owned();
    let mut measurements = Vec::with_capacity(KERNELS.len());
    for kernel in KERNELS {
        let emitted = emit(kernel)?;
        let [rf, cf, rb, cb] = measure(&emitted, kernel.reference, iterations)
            .map_err(|err| io::Error::other(format!("{}: {err}", kernel.name)))?;
        let timing = |recant_ns_per_op, reference_ns_per_op| Timing {
            recant_ns_per_op,
            reference_ns_per_op,
        };
        measurements.push(Measurement {
            kernel: kernel.name,
            forward: timing(rf, cf),
            backward: timing(rb, cb),
        });
    }
    Ok(Report {
        compiler,
        arch: env::consts::ARCH,
        iterations,
        measurements,
    })
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "opt-in")]
    use super::*;

    #[cfg(feature = "opt-in")]
    #[test]
    #[ignore = "audit: native_bench cargo+cc runner test"]
    fn reject_wrong_reference_and_inverse_before_timing() {
        let kernel = &KERNELS[0];
        let emitted = emit(kernel).unwrap();
        let wrong = kernel.reference.replacen("v[0] ^=", "v[0] +=", 1);
        let err = measure(&emitted, &wrong, 32).unwrap_err();
        assert!(err.to_string().contains("forward mismatch"), "{err}");
        let broken = emitted.replacen(
            "rc_main_b(uint32_t *restrict v)\n{",
            "rc_main_b(uint32_t *restrict v)\n{ v[0] ^= 1u;",
            1,
        );
        let err = measure(&broken, kernel.reference, 32).unwrap_err();
        assert!(err.to_string().contains("Recant inverse mismatch"), "{err}");
    }
}
