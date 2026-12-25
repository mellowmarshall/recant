use super::recover::{RecoveryConfig, run_recovering_pass};
use super::{Cst, Failure, run_complete, run_complete_pass, run_recovering};
use crate::grammar::Rule;
use crate::lexer::lex;
use crate::parse::stack::can_parse_inline;
use crate::parse::{PARSE_STACK, RECOVERY, Tokens, syntax};

fn on_test_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(PARSE_STACK)
            .spawn_scoped(s, recant_meter::carry(f))
            .expect("start parse test thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

fn cst_eq(a: &Cst, b: &Cst) -> bool {
    a.rule == b.rule
        && a.start == b.start
        && a.end == b.end
        && a.kids.len() == b.kids.len()
        && a.kids.iter().zip(&b.kids).all(|(x, y)| cst_eq(x, y))
}

fn opt_cst_eq(a: Option<&Cst>, b: Option<&Cst>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => cst_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

fn assert_failure_eq(a: &Failure, b: &Failure, src: &str) {
    assert_eq!(a.at, b.at, "failure offset mismatch for {src:?}");
    assert_eq!(
        a.expected, b.expected,
        "failure expected set mismatch for {src:?}"
    );
    assert_eq!(
        a.too_deep, b.too_deep,
        "failure too_deep mismatch for {src:?}"
    );
}

#[test]
fn two_pass_run_complete_matches_single_pass_on_valid_and_invalid_inputs() {
    let valid_cases = [
        "edition \"2027\"\nx: u32\nfn main() {\n  x += (1 + (2 * 3)) ^ 4\n}\n",
        "edition \"2027\"\nconst A: [u32; 3] = [1, 2, 3]\nconst T: (u32, u32) = ((1 + 2), (3 + 4))\nfn main() {\n  skip\n}\n",
        "edition \"2027\"\nstruct Pair { a: u32, b: u32 }\nconst fn sum(p: Pair) -> u32 {\n  let mut acc: u32 = p.a;\n  acc += p.b;\n  acc\n}\nfn main() {\n  skip\n}\n",
    ];
    for src in valid_cases {
        let lexed = lex(src);
        let stream = Tokens {
            toks: &lexed.tokens,
            source: Some(src),
        };
        let fast = run_complete(&stream, Rule::ModernProgram).expect("two-pass accepts valid");
        let reference =
            run_complete_pass(&stream, Rule::ModernProgram, true).expect("single-pass accepts");
        assert!(cst_eq(&fast, &reference), "CST mismatch for {src:?}");
    }

    let deep = format!(
        "edition \"2027\"\nx: u32\nfn main() {{\n  x += {}1{}\n}}\n",
        "(".repeat(180),
        ")".repeat(180)
    );
    let invalid_cases = [
        "",
        "edition \"2027\"\nfn main() {\n  x += += 1\n}\n",
        "edition \"2027\"\nfn main() {\n  x += (1 + 2\n}\n",
        "edition \"2027\"\nconst A = [1, 2,\nfn main() { skip }\n",
        "edition \"2027\"\nfn main() { skip } trailing\n",
        "edition \"2027\"\nfn main() {\n  if x == { skip }\n}\n",
        "edition \"2027\"\nfn main() {\n  match x { 0 => }\n}\n",
        deep.as_str(),
    ];
    for src in invalid_cases {
        on_test_stack(|| {
            let lexed = lex(src);
            let stream = Tokens {
                toks: &lexed.tokens,
                source: Some(src),
            };
            let fast = run_complete(&stream, Rule::ModernProgram).expect_err("two-pass rejects");
            let reference =
                run_complete_pass(&stream, Rule::ModernProgram, true).expect_err("single-pass");
            assert_failure_eq(&fast, &reference, src);
            let diag_fast = syntax(fast.at, &fast.expected, &lexed.tokens, src.len());
            let diag_ref = syntax(reference.at, &reference.expected, &lexed.tokens, src.len());
            assert_eq!(diag_fast, diag_ref, "diagnostic mismatch for {src:?}");
        });
    }
}

#[test]
fn recovering_parser_matches_unmemoized_single_pass_on_legacy_programs() {
    assert!(!super::memo::kept_reaches(RECOVERY.item));
    assert!(!super::memo::kept_reaches(RECOVERY.unit));
    let deep_recovery = format!(
        "x0 x1\nprocedure main\n  x0 += ;\n  x1 ^= {}x0{}\n",
        "(".repeat(200),
        ")".repeat(200)
    );
    let cases = [
        "x0 x1\nprocedure main\n  x0 += ((x1 + 1) ^ (x1 & 3));\n  if x0 == 0 then x1 += (x0 + 2) else skip fi x0 == 0\n",
        "x0 x1\nprocedure a\n  skip;\nprocedure b\n  x1 += += x0\nprocedure main\n  call\n",
        "x0 x1\nprocedure main\n  if x0 == 1 then x1 += 1 x0 == 1;\n  x0 <=> \n",
        "x0 x1\nprocedure main\n  x0 += ((x1 + 1) ^ (x1 & 3));\n  x0 += += 1;\n  x0 += ((x1 + 2) ^ (x1 & 7))\n",
        "x0 x1\nprocedure main\n  x0 += x1 x1;\n  x0 += 1 * * 2\n",
        "x0 x1\nprocedure main\n  x0 ^= x1 << 7 @;\n  x0 rotl=\n",
        "",
        deep_recovery.as_str(),
    ];
    let unmemoized = RecoveryConfig {
        track: true,
        abort_on_error: false,
        memo_safe: false,
    };
    for src in cases {
        on_test_stack(|| {
            let lexed = lex(src);
            let stream = Tokens {
                toks: &lexed.tokens,
                source: None,
            };
            let fast = run_recovering(&stream, Rule::Program, &RECOVERY);
            let reference =
                run_recovering_pass(&stream, Rule::Program, &RECOVERY, unmemoized).recovered;
            assert!(
                opt_cst_eq(fast.tree.as_ref(), reference.tree.as_ref()),
                "recovered CST mismatch for {src:?}"
            );
            assert_eq!(
                fast.errors, reference.errors,
                "recovered errors mismatch for {src:?}"
            );
            assert_eq!(
                fast.too_deep, reference.too_deep,
                "recovered too_deep mismatch for {src:?}"
            );
            assert_eq!(
                fast.too_many, reference.too_many,
                "recovered too_many mismatch for {src:?}"
            );
        });
    }
}

#[test]
fn inline_parse_threshold_spawns_for_deep_or_importing_inputs() {
    assert!(can_parse_inline("x\nprocedure main\n  x += 1\n", false));
    assert!(can_parse_inline("x\nprocedure main\n  x += 1\n", true));
    assert!(!can_parse_inline(
        "import \"a.rc\"\nprocedure main\n  skip\n",
        true
    ));
    let open = "(".repeat(89);
    let close = ")".repeat(89);
    let deep_parens = format!("x y\nprocedure main\n  x += {open}y{close}\n");
    assert!(!can_parse_inline(&deep_parens, false));
    let many_nots = format!("x y\nprocedure main\n  x += {}y\n", "!".repeat(900));
    assert!(!can_parse_inline(&many_nots, false));
    let large = format!("x\nprocedure main\n  {}\n", "skip;\n  ".repeat(300));
    assert!(!can_parse_inline(&large, false));
    let deep_legacy_if = format!("x\nprocedure main\n{}", "if x then ".repeat(150));
    assert!(deep_legacy_if.len() <= 1536);
    assert!(!can_parse_inline(&deep_legacy_if, false));
    let deep_legacy_from = format!("x\nprocedure main\n{}", "from 1 do ".repeat(120));
    assert!(!can_parse_inline(&deep_legacy_from, false));
    let deep_legacy_with = format!("x\nprocedure main\n{}", "with skip do ".repeat(115));
    assert!(!can_parse_inline(&deep_legacy_with, false));
    let deep_legacy_local = format!("x\nprocedure main\n{}", "local a = 0 do ".repeat(100));
    assert!(!can_parse_inline(&deep_legacy_local, false));
    let comment_masked_parens = format!(
        "x\nprocedure main\n  x += {}1\n",
        "((((((((//))))))))\n".repeat(12)
    );
    assert!(!can_parse_inline(&comment_masked_parens, false));
    let deep_angles = format!("const C = {}{}\n", "A::<(".repeat(8), "A::<".repeat(86));
    assert!(!can_parse_inline(&deep_angles, false));
    let many_words = format!("x\nprocedure main\n  {}\n", "skip; ".repeat(100));
    assert!(!can_parse_inline(&many_words, false));
    let deep_const_if = format!("edition \"2027\"\nconst C = {}0\n", "if ".repeat(87));
    assert!(!can_parse_inline(&deep_const_if, false));
    let deep_const_match = format!("edition \"2027\"\nconst C = {}0\n", "match ".repeat(87));
    assert!(!can_parse_inline(&deep_const_match, false));
    let deep_mixed_with = format!(
        "x\nprocedure main\n{}x += {}{}x\n",
        "with ".repeat(90),
        "((((((((//))))))))\n".repeat(6),
        "!".repeat(32)
    );
    assert!(!can_parse_inline(&deep_mixed_with, false));
    let eof_nesting_ok = format!("{}if", "if ".repeat(23));
    assert!(can_parse_inline(&eof_nesting_ok, false));
    let eof_nesting_kw = format!("{}if", "if ".repeat(24));
    assert!(!can_parse_inline(&eof_nesting_kw, false));
}
