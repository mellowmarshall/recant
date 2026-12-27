use crate::support::{Ran, Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

fn spec(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang")
        .join(name);
    p.to_str().expect("utf-8 path").to_owned()
}

fn tmp(tag: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("native-{tag}"));
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn on(engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run"];
    all.extend(args);
    all.extend(["--engine", engine]);
    recant_native(&all, &tmp("shared"), None)
}

const COPY: &str = "n b i\nprocedure main\n  in_exch n;\n  from i == 0 do\n    skip\n  loop\n    in_exch b;\n    out_commit b;\n    burn b;\n    i += 1\n  until i == n\n";

#[test]
fn run_native_matches_mir_on_io_stops_memory_and_the_backward_run() {
    let (stream, called) = (spec("io/stream.rc"), spec("examples/called_loop.rc"));
    let arrays = spec("ed2027/array_expr_reads.rc");
    let cases: [Vec<&str>; 6] = [
        vec![&stream, "--store", "0,0", "--input", "7,13"],
        vec![&stream, "--store", "0,0", "--input", "7"],
        vec![&stream, "--store", "5,0", "--input", "7"],
        vec![&called, "--store", "0,3"],
        vec![&called, "--store", "3,3", "--backward"],
        vec![&arrays],
    ];
    for args in cases {
        let mir = on(
            "mir",
            &[&args[..], &["--fuel", "4096", "--budget", "4096"]].concat(),
        );
        let native = on("native", &args);
        assert_eq!(
            (native.code, &native.out),
            (mir.code, &mir.out),
            "{args:?}: {native:?}"
        );
    }
}

#[test]
fn test_native_checks_each_vector_and_reports_a_wrong_one() {
    for file in [
        "io/stream.rc",
        "examples/called_loop.rc",
        "examples/memory/memory_xor.rc",
    ] {
        let r = recant_native(
            &["test", &spec(file), "--engine", "native"],
            &tmp("shared"),
            None,
        );
        assert_eq!(r.code, Exit::Ok, "{file}: {r:?}");
    }
    let wrong = Temp::with(
        "wrong.rc",
        "// run: [0, 3] -> [4, 3]\n\ni n\n\nprocedure main\n  from i == 0 do\n    i += 1\n  loop\n    skip\n  until i == n\n",
    );
    let r = recant_native(
        &[
            "test",
            wrong.path().to_str().expect("path"),
            "--engine",
            "native",
        ],
        &tmp("shared"),
        None,
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out.contains("native forward: want [4, 3], got [3, 3]"),
        "{r:?}"
    );
}

#[test]
fn native_refuses_the_mir_and_emu_only_options_and_other_commands() {
    let file = spec("examples/called_loop.rc");
    for (args, msg) in [
        (vec!["--json"], "--json requires --engine mir or emu"),
        (vec!["--trace"], "--trace requires --engine mir"),
        (vec!["--fuel", "9"], "`--fuel` is for --engine mir"),
        (vec!["--steps", "9"], "`--steps` is for --engine emu"),
    ] {
        let r = on("native", &[&[file.as_str()][..], &args].concat());
        assert_eq!(r.code, Exit::Usage, "{args:?}: {r:?}");
        assert!(r.err.contains(msg), "{args:?}: {r:?}");
    }
    let r = recant(&["fuzz", &file, "--engine", "native"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
}

fn copier() -> (Temp, Temp, PathBuf) {
    let (src, c) = (Temp::with("copy.rc", COPY), Temp::new("copy.c"));
    let r = recant(&[
        "build",
        src.path().to_str().expect("path"),
        "--emit",
        "c",
        "-o",
        c.path().to_str().expect("path"),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let bin = c.path().with_extension("bin");
    let cc = Command::new("cc")
        .args([
            "-O2",
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
        ])
        .arg(c.path())
        .arg("-o")
        .arg(&bin)
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    (src, c, bin)
}

#[test]
fn native_reads_a_file_as_bytes_and_writes_output_bytes() {
    let (_src, _c, bin) = copier();
    let bytes: Vec<u8> = (0..=255u8).chain(*b"\n\0end").collect();
    let input = Temp::new("copy.in");
    std::fs::write(input.path(), &bytes).expect("write input");
    let o = Command::new(&bin)
        .args([
            "--input-file",
            input.path().to_str().expect("path"),
            "--output-bytes",
        ])
        .output()
        .expect("run copy");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(o.stdout, bytes);
    let n = bytes.len();
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        format!("[{n}, 0, {n}]\n")
    );
    std::fs::write(input.path(), b"").expect("empty input");
    let o = Command::new(&bin)
        .args([
            "--input-file",
            input.path().to_str().expect("path"),
            "--output-bytes",
        ])
        .output()
        .expect("run copy");
    assert_eq!((o.status.code(), o.stdout.len()), (Some(0), 0), "{o:?}");
    let both = Command::new(&bin)
        .args([
            "--input",
            "1",
            "--input-file",
            input.path().to_str().expect("path"),
        ])
        .output()
        .expect("run copy");
    assert_eq!(both.status.code(), Some(2), "{both:?}");
    let missing = Command::new(&bin)
        .args(["--input-file", "/nonexistent/recant-input"])
        .output()
        .expect("run copy");
    assert_eq!(missing.status.code(), Some(7), "{missing:?}");
    let _ = std::fs::remove_file(&bin);
}

#[test]
fn run_native_passes_a_store_too_long_for_one_argument() {
    let big = Temp::with(
        "big.rc",
        "edition \"2027\"\na: [u32; 70000];\ni: u32;\nfn main() {\n  a[0] += 7;\n  i += a[0]\n}\n",
    );
    let file = big.path().to_str().expect("path");
    let (mir, native) = (on("mir", &[file]), on("native", &[file]));
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert_eq!((native.code, native.out), (mir.code, mir.out));
}

#[cfg(unix)]
#[test]
fn the_native_cache_is_private_and_rebuilds_a_bad_binary() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp(&format!("private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a fresh directory");
    let file = spec("examples/memory/memory_xor.rc");
    let args = [
        "run",
        file.as_str(),
        "--engine",
        "native",
        "--store",
        "0,0,0,5,6,7",
    ];
    let good = recant_native(&args, &dir, None);
    assert_eq!(
        (good.code, good.out.as_str()),
        (Exit::Ok, "[12, 0, 0, 5, 6, 7]\n"),
        "{good:?}"
    );
    let cache = std::fs::read_dir(&dir)
        .expect("read tmp")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("recant-native-"))
        })
        .expect("the cache directory");
    let mode = |p: &Path| std::fs::metadata(p).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode(&cache), 0o700);
    for entry in std::fs::read_dir(&cache)
        .expect("read cache")
        .filter_map(Result::ok)
    {
        let bin = entry.path();
        assert_eq!(mode(&bin), 0o700, "{}", bin.display());
        std::fs::write(&bin, "#!/bin/sh\necho planted\n").expect("plant");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    }
    let rebuilt = recant_native(&args, &dir, None);
    assert_eq!(rebuilt.out, good.out, "{rebuilt:?}");
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    let open = recant_native(&args, &dir, None);
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert_eq!(open.code, Exit::Compile, "{open:?}");
    assert!(
        open.err.contains("no one else can read or write"),
        "{open:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_native_cache_keys_the_compiler_command_and_the_portable_high_product_matches_mir() {
    let file = spec("ed2027/wide_div_mul.rc");
    let words =
        "4294967295,4294967295,4294967295,4294967295,0,0,0,2147483648,4294967293,4294967295";
    let store = format!("{words},0,0,0,0,0,0,0,0,0,0,0,0");
    let args = [
        "run",
        file.as_str(),
        "--engine",
        "native",
        "--store",
        store.as_str(),
    ];
    let dir = tmp("cc-key");
    let _ = std::fs::remove_dir_all(&dir);
    let dir = tmp("cc-key");
    let mir = recant(&["run", file.as_str(), "--store", store.as_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let mut seen = 0;
    for cc in ["cc", "cc -U__SIZEOF_INT128__"] {
        let r = recant_native(&args, &dir, Some(cc));
        assert_eq!(r.code, Exit::Ok, "{cc}: {r:?}");
        assert_eq!(r.out, mir.out, "{cc}");
        let built = std::fs::read_dir(&dir)
            .expect("the temporary directory")
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .flat_map(|d| {
                std::fs::read_dir(d.path())
                    .expect("the cache")
                    .filter_map(Result::ok)
            })
            .filter(|e| e.file_name().len() == 16)
            .count();
        assert_eq!(built, seen + 1, "{cc}: a binary of its own");
        seen = built;
    }
}

#[test]
fn run_native_builds_with_cc_from_the_environment() {
    let file = spec("examples/called_loop.rc");
    let args = ["run", file.as_str(), "--engine", "native", "--store", "0,3"];
    let r = recant_native(&args, &tmp("cc"), Some("/nonexistent/recant-cc"));
    assert_eq!(r.code, Exit::Compile, "{r:?}");
    assert!(
        r.err.contains("cannot run `/nonexistent/recant-cc`"),
        "{r:?}"
    );
}

#[test]
fn run_native_stops_a_tail_recursion_with_sfuel_as_mir_does() {
    let cases = [
        (
            "self_only.rc",
            "procedure self\n  call self\nprocedure main\n  call self\n",
        ),
        (
            "ping_pong.rc",
            "procedure ping\n  call pong\nprocedure pong\n  call ping\nprocedure main\n  call ping\n",
        ),
    ];
    for (tag, src) in cases {
        let file = Temp::with(tag, src);
        let path = file.path().to_str().expect("utf-8 path");
        for back in [false, true] {
            let mut args = vec![path];
            if back {
                args.push("--backward");
            }
            let mir = on("mir", &args);
            assert_eq!(mir.out.trim_end(), "stop SFuel", "{tag}: {mir:?}");
            let started = std::time::Instant::now();
            let native = on("native", &args);
            assert!(
                started.elapsed() < std::time::Duration::from_secs(30),
                "{tag}"
            );
            assert_eq!(
                (native.code, &native.out),
                (mir.code, &mir.out),
                "{tag} {args:?}: {native:?}"
            );
        }
    }
}

fn is_cache_binary(name: &std::ffi::OsStr) -> bool {
    let Some(s) = name.to_str() else {
        return false;
    };
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn cached_binaries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .expect("read tmp")
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .flat_map(|d| {
            std::fs::read_dir(d.path())
                .expect("read cache")
                .filter_map(Result::ok)
        })
        .filter(|e| is_cache_binary(&e.file_name()))
        .map(|e| e.path())
        .collect()
}

#[cfg(unix)]
fn file_id(path: &Path) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).expect("binary metadata");
    (meta.dev(), meta.ino())
}

#[test]
fn run_native_round_trip_matches_mir_and_reuses_cached_binary() {
    let dir = tmp(&format!("round-trip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a fresh directory");

    let mem = spec("examples/memory/memory_xor.rc");
    let mem_args = [
        "run",
        mem.as_str(),
        "--engine",
        "native",
        "--round-trip",
        "--store",
        "0,0,0,5,6,7",
    ];
    let mir = recant(&[
        "run",
        mem.as_str(),
        "--engine",
        "mir",
        "--round-trip",
        "--store",
        "0,0,0,5,6,7",
    ]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = recant_native(&mem_args, &dir, Some("cc"));
    assert_eq!(first.code, Exit::Ok, "{first:?}");
    assert_eq!(first.out, "[12, 0, 0, 5, 6, 7]\nroundtrip: ok\n");
    assert_eq!(first.out, mir.out);
    let bins = cached_binaries(&dir);
    assert_eq!(bins.len(), 1, "{bins:?}");
    #[cfg(unix)]
    let first_id = file_id(&bins[0]);

    let second = recant_native(&mem_args, &dir, Some("cc"));
    assert_eq!((second.code, &second.out), (first.code, &first.out));
    let bins_after = cached_binaries(&dir);
    assert_eq!(bins_after, bins);
    #[cfg(unix)]
    assert_eq!(file_id(&bins_after[0]), first_id);

    let assert_file = spec("examples/assert_call.rc");
    let fwd_stop = recant_native(
        &[
            "run",
            assert_file.as_str(),
            "--engine",
            "native",
            "--round-trip",
            "--store",
            "0,5",
        ],
        &dir,
        Some("cc"),
    );
    assert_eq!(fwd_stop.code, Exit::Diagnostics, "{fwd_stop:?}");
    assert_eq!(
        fwd_stop.out,
        "stop SAssert\nroundtrip: failed (forward: stop SAssert)\n"
    );

    let burn = spec("examples/memory/burn.rc");
    let back_stop = recant_native(
        &[
            "run",
            burn.as_str(),
            "--engine",
            "native",
            "--round-trip",
            "--store",
            "3,0",
        ],
        &dir,
        Some("cc"),
    );
    assert_eq!(back_stop.code, Exit::Diagnostics, "{back_stop:?}");
    assert_eq!(
        back_stop.out,
        "[0, 3]\nroundtrip: failed (backward: stop SHorizon)\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
