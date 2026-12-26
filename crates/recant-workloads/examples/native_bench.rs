#![doc = "Run the full native suite. JSON goes to stdout and Markdown to stderr or the file given by --markdown PATH."]

#[cfg(feature = "std")]
fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let path = match args.as_slice() {
        [] => None,
        [flag, path] if flag == "--markdown" => Some(path),
        _ => {
            return Err(std::io::Error::other(
                "usage: native_bench [--markdown PATH]",
            ));
        }
    };
    let report = recant_workloads::native_bench::run(2_000_000)?;
    match path {
        Some(path) => std::fs::write(path, report.to_markdown())?,
        None => eprint!("{}", report.to_markdown()),
    }
    println!("{}", report.to_json());
    Ok(())
}

#[cfg(not(feature = "std"))]
fn main() {
    panic!("the native benchmark requires the std feature");
}
