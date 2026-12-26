#![doc = "Run the canonical PVT suite. Select --json or --markdown on stdout.
Use --samples N, --hz HZ and --margin FRACTION to change the default sampling plan."]

use recant_energy::pvt_yield::{YieldConfig, pvt_yield_suite, render_json, render_markdown};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut config = YieldConfig::default();
    let mut markdown = false;
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--json" => markdown = false,
            "--markdown" => markdown = true,
            "--samples" => config.samples = value()?.parse().map_err(|_| "invalid sample count")?,
            "--hz" => config.nominal_hz = value()?.parse().map_err(|_| "invalid frequency")?,
            "--margin" => config.target_margin = value()?.parse().map_err(|_| "invalid margin")?,
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let reports = pvt_yield_suite(config)?;
    let render = if markdown {
        render_markdown
    } else {
        render_json
    };
    println!("{}", render(&reports));
    Ok(())
}
