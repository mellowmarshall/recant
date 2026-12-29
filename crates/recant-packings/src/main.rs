#![doc = "Native bilinear packing proof and simulation CLI."]

fn main() -> std::process::ExitCode {
    match recant_packings::cli::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            std::process::ExitCode::FAILURE
        }
    }
}
