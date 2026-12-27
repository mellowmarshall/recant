use recant_ast::runs::Outcome;

/// The width of the store the native program prints: its variables and,
/// when it uses the memory, the declared memory (#2012).
pub(crate) fn width(c: &str) -> usize {
    let define = |name: &str| {
        let line = c
            .lines()
            .find_map(|l| l.strip_prefix(&format!("#define {name} ")));
        let digits = line
            .expect("defined")
            .trim_matches(|ch: char| !ch.is_ascii_digit());
        digits.parse::<usize>().expect("a size")
    };
    define("RC_NVARS") + define("RC_MEMORY") * define("RC_MSIZE")
}

/// `o` with a store's left-out trailing words as 0, to `width` words.
pub(crate) fn padded(o: &Outcome, width: usize) -> Outcome {
    match o {
        Outcome::Ok(ws) => {
            let mut ws = ws.clone();
            ws.resize(ws.len().max(width), 0);
            Outcome::Ok(ws)
        }
        stop => stop.clone(),
    }
}
