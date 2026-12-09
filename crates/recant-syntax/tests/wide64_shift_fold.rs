#![doc = "64-bit shifts by compound constant amounts lower as the folded literal amount and print stably."]

use recant_syntax::print::print;
use recant_syntax::{parse, parse_checked};

const AMOUNTS: [(&str, u32); 12] = [
    ("64 - A", 45),
    ("A + B", 32),
    ("32 + A", 51),
    ("A - A", 0),
    ("64 - 0", 64),
    ("A * 2", 38),
    ("A & 63", 19),
    ("(A + B) - 1", 31),
    ("A + B + 1", 33),
    ("B / B", 1),
    ("(64 - A) + A - 1", 63),
    ("A * B / B + 46", 65),
];

const SHIFTS: [(&str, &str); 3] = [("u64", "<<"), ("u64", ">>"), ("i64", ">>$")];

fn source(ty: &str, op: &str, amount: &str) -> String {
    format!(
        "edition \"2027\"\na: {ty}\nout: {ty}\nfn f<const A: u32, const B: u32>(x: &{ty}, y: &mut {ty}) {{ y ^= x {op} ({amount}) }}\nfn main() {{ cant f::<19, 13>(&a, &mut out) }}\n"
    )
}

#[test]
fn compound_constant_amounts_lower_as_their_literal() {
    for (ty, op) in SHIFTS {
        for (amount, value) in AMOUNTS {
            let text = source(ty, op, amount);
            let tree = parse_checked(&text).unwrap_or_else(|d| panic!("{text}\n{d:?}"));
            let literal = parse_checked(&source(ty, op, &value.to_string())).unwrap();
            assert_eq!(tree.unspanned(), literal.unspanned(), "{text}");
            assert_eq!(print(&tree), print(&literal), "{text}");
        }
    }
}

#[test]
fn compound_constant_amounts_print_stably() {
    for (ty, op) in SHIFTS {
        for (amount, _) in AMOUNTS {
            let text = source(ty, op, amount);
            let tree = parse_checked(&text).unwrap();
            let printed = print(&tree);
            let again = parse(&printed).unwrap_or_else(|d| panic!("{printed}\n{d:?}"));
            assert_eq!(print(&again), printed, "{text}");
            assert_eq!(tree.unspanned(), again.unspanned(), "{text}");
        }
    }
}

#[test]
fn runtime_amounts_keep_the_variable_shift_network() {
    for (ty, op) in SHIFTS {
        let text = format!(
            "edition \"2027\"\na: {ty}\nn: u32\nout: {ty}\nfn main() {{ out ^= a {op} (n + 1) }}\n"
        );
        let tree = parse_checked(&text).unwrap();
        let printed = print(&tree);
        assert!(printed.contains("n + 1 & 31"), "{printed}");
        assert_eq!(print(&parse(&printed).unwrap()), printed, "{text}");
    }
}
