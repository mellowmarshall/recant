use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub struct Native(PathBuf);

impl Drop for Native {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Native {
    pub fn compile(source: &str, cc: &str, flags: &[&str]) -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("spatial-mt-{}-{serial}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let bin = Self(path);
        fs::write(bin.0.join("actors.c"), source).unwrap();
        let out = Command::new(cc)
            .current_dir(&bin.0)
            .args([
                "-std=c11",
                "-pthread",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-Wpedantic",
            ])
            .args(flags)
            .args(["actors.c", "-o", "actors"])
            .output()
            .map_err(|e| format!("{cc}: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{cc} {flags:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(bin)
    }

    /// Files avoid a full pipe blocking a verbose report or sanitizer diagnostic.
    pub fn run(&self, args: &[&str]) -> (ExitStatus, String, String) {
        let stdout = self.0.join("out");
        let stderr = self.0.join("err");
        let mut child = Command::new(self.0.join("actors"))
            .args(args)
            .stdout(File::create(&stdout).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("spatial actors stalled for {args:?}");
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        (
            status,
            fs::read_to_string(stdout).unwrap(),
            fs::read_to_string(stderr).unwrap(),
        )
    }

    pub fn success(&self, args: &[&str]) -> String {
        let (status, stdout, stderr) = self.run(args);
        assert!(
            status.success() && stderr.is_empty(),
            "{args:?} {status} {stderr}"
        );
        stdout.trim_end().to_owned()
    }

    pub fn rejects(&self, args: &[&str], error: &str) {
        let (status, stdout, stderr) = self.run(args);
        assert_eq!(status.code(), Some(1), "{args:?} {stderr}");
        assert!(stdout.is_empty(), "{args:?} {stdout}");
        assert_eq!(stderr, format!("spatial: {error}\n"), "{args:?}");
    }
}

/// Probe the toolchain independently so a broken generated binary always fails.
pub fn available(cc: &str, flags: &[&str]) -> bool {
    let probe = "#include <pthread.h>\nstatic void *worker(void *p) { return p; }\n\
        int main(void) { pthread_t t; return pthread_create(&t, 0, worker, 0) || pthread_join(t, 0); }\n";
    match Native::compile(probe, cc, flags) {
        Ok(bin) => {
            let (status, _, stderr) = bin.run(&[]);
            if status.success() && stderr.is_empty() {
                return true;
            }
            eprintln!("Unavailable {cc} {flags:?} probe: {status} {stderr}");
        }
        Err(reason) => eprintln!("Unavailable probe: {reason}"),
    }
    false
}

pub const TSAN: &[&str] = &["-O1", "-g", "-fsanitize=thread"];
