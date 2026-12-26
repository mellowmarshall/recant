#![doc = "Print the full system decision pack as JSON or use --markdown for the tables."]

use recant_baseline::system_report::system_breakeven;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = system_breakeven()?;
    match args.as_slice() {
        [] => println!("{}", report.to_json()),
        [flag] if flag == "--markdown" => print!("{}", report.to_markdown()),
        _ => return Err("usage: system_breakeven [--markdown]".into()),
    }
    Ok(())
}
