//! Held near misses and agreements for #578 (phi entries and numbered-value
//! order): `llvm-as` rejects every near miss and both readers refuse each at
//! the gate; `llvm-as` accepts every agreement and both readers accept each.

use super::phi_order_ir;
use std::path::PathBuf;

pub fn check(
    tools: &(PathBuf, PathBuf),
    text: &str,
    text_dbg: &str,
    llvm: impl Fn(&(PathBuf, PathBuf), &str, &str) -> Option<String>,
) {
    let sym_of = |src: &str, at: &str| {
        let line = src
            .lines()
            .find(|l| l.starts_with("define ") && l.contains(at))
            .expect("the function");
        let rest = &line[line.find(" @").expect("@") + 2..];
        rest[..rest.find('(').expect("(")].to_string()
    };
    let all_misses = phi_order_ir::near_misses(text)
        .into_iter()
        .map(|m| (text, m))
        .chain(
            phi_order_ir::near_misses_dbg(text_dbg)
                .into_iter()
                .map(|m| (text_dbg, m)),
        );
    for (k, (src, nm)) in all_misses.enumerate() {
        let sym = sym_of(src, nm.at);
        assert!(
            llvm(tools, &nm.ir, &format!("phi-order-nm-{k}")).is_none(),
            "llvm-as accepted near miss: {}",
            nm.what
        );
        let l = recant_lift::lift(&nm.ir, &sym).map_err(|e| e.to_string());
        let c = recant_smt::llvm_ir::read(&nm.ir, &sym);
        assert!(
            matches!(l, Err(ref e) if e.contains(nm.want)),
            "lifter did not refuse `{}` by `{}`: {l:?}",
            nm.what,
            nm.want
        );
        assert!(
            matches!(c, Err(ref e) if e.contains(nm.want)),
            "checker did not refuse `{}` by `{}`: {c:?}",
            nm.what,
            nm.want
        );
    }
    for (k, ok) in phi_order_ir::agreements(text).into_iter().enumerate() {
        let sym = sym_of(text, ok.at);
        assert!(
            llvm(tools, &ok.ir, &format!("phi-order-ok-{k}")).is_some(),
            "llvm-as rejected agreement: {}",
            ok.what
        );
        assert!(recant_lift::lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
        assert!(
            recant_smt::llvm_ir::read(&ok.ir, &sym).is_ok(),
            "{}",
            ok.what
        );
    }
}
