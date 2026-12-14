#![doc = "The CPU time of a child process (#2122): a small C99 launcher, built through the native cache, forks and runs the program, waits for it, and writes its wall time (fork to reap, `CLOCK_MONOTONIC`) and its CPU time (user plus system, `getrusage(RUSAGE_CHILDREN)`) to a file. The program keeps the launcher's standard streams, and the launcher exits as the program did, so a caller reads the run as it would read the program's own."]

use crate::native_cache;
use std::path::PathBuf;
use std::process::{Command, Output};

const LAUNCHER: &str = r#"#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static long long tv(struct timeval t) { return (t.tv_sec * 1000000LL + t.tv_usec) * 1000LL; }

int main(int argc, char **argv) {
    struct timespec a, b;
    struct rusage r;
    struct rlimit none = {0, 0};
    int status, gate[2];
    char failed;
    pid_t pid;
    FILE *f;
    if (argc < 3 || pipe(gate) != 0 || fcntl(gate[1], F_SETFD, FD_CLOEXEC) != 0) return 125;
    clock_gettime(CLOCK_MONOTONIC, &a);
    pid = fork();
    if (pid < 0) return 125;
    if (pid == 0) {
        close(gate[0]);
        execv(argv[2], argv + 2);
        failed = 1;
        _exit(write(gate[1], &failed, 1) == 1 ? 127 : 126);
    }
    close(gate[1]);
    if (read(gate[0], &failed, 1) != 0) {
        waitpid(pid, &status, 0);
        return 127;
    }
    if (waitpid(pid, &status, 0) != pid) return 125;
    clock_gettime(CLOCK_MONOTONIC, &b);
    if (getrusage(RUSAGE_CHILDREN, &r) != 0) return 125;
    f = fopen(argv[1], "w");
    if (!f) return 125;
    fprintf(f, "%lld %lld\n",
            (b.tv_sec - a.tv_sec) * 1000000000LL + (b.tv_nsec - a.tv_nsec),
            tv(r.ru_utime) + tv(r.ru_stime));
    if (fclose(f) != 0) return 125;
    if (WIFSIGNALED(status)) {
        setrlimit(RLIMIT_CORE, &none);
        signal(WTERMSIG(status), SIG_DFL);
        raise(WTERMSIG(status));
        return 128 + WTERMSIG(status);
    }
    return WEXITSTATUS(status);
}
"#;

#[doc = "The time one run took, in nanoseconds: wall and CPU (user plus system)."]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spent {
    pub(crate) wall_ns: u64,
    pub(crate) cpu_ns: u64,
}

#[doc = "The built launcher."]
pub(crate) struct Timer {
    bin: PathBuf,
}

impl Timer {
    #[doc = "Build the launcher, or find it in the native cache."]
    pub(crate) fn new() -> Result<Self, String> {
        let bin = native_cache::binary(LAUNCHER, false)?;
        Ok(Timer { bin })
    }

    #[doc = "Run `cmd` through the launcher, as `Command::output` would, with the time it took. A program that cannot start is an `Err`, as it is for `Command::output`."]
    pub(crate) fn output(&self, cmd: &Command) -> std::io::Result<(Output, Spent)> {
        let dir = native_cache::dir().map_err(std::io::Error::other)?;
        let file = native_cache::Scratch(native_cache::fresh(&dir, "spent"));
        let o = Command::new(&self.bin)
            .arg(&file.0)
            .arg(cmd.get_program())
            .args(cmd.get_args())
            .output()?;
        let text = std::fs::read_to_string(&file.0).map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("the program did not start ({})", o.status),
            )
        })?;
        let mut ns = text.split_whitespace().map(str::parse::<u64>);
        match (ns.next(), ns.next()) {
            (Some(Ok(wall_ns)), Some(Ok(cpu_ns))) => Ok((o, Spent { wall_ns, cpu_ns })),
            _ => Err(std::io::Error::other(format!(
                "the launcher wrote `{}`, not two times",
                text.trim_end()
            ))),
        }
    }
}
