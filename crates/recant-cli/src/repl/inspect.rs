use super::engine::{self, Runner};
use super::exec::{self, Limits, Store};
use super::input::head;
use super::session::{Defs, Section};
use super::{Reply, check, render};
use recant_backend::regs::Home;
use recant_mir::ir::Dir;
use recant_syntax::const_typed::ConstShape;
use recant_syntax::render::string;

fn with(text: String, value: Option<String>, fields: String) -> Result<Reply, String> {
    Ok(Reply {
        text,
        value,
        fields,
    })
}

pub(super) fn shape(s: &ConstShape) -> String {
    match s {
        ConstShape::Scalar(t) => format!("{t:?}").to_lowercase(),
        ConstShape::Array(e, n) => format!("[{}; {n}]", shape(e)),
        ConstShape::Tuple(es) => {
            let items: Vec<String> = es.iter().map(shape).collect();
            let comma = if es.len() == 1 { "," } else { "" };
            format!("({}{comma})", items.join(", "))
        }
        ConstShape::Struct(n, _) | ConstShape::Enum(n) => n.clone(),
    }
}

fn declared(defs: &Defs, name: &str) -> Option<String> {
    defs.entries
        .iter()
        .filter(|e| e.section == Section::Decl && e.key.as_deref() == Some(name))
        .find_map(|e| {
            let h = head(&e.text);
            let trimmed = h.trim();
            let (secret, rest) = match trimmed
                .strip_prefix("secret")
                .filter(|r| r.starts_with(char::is_whitespace))
            {
                Some(r) => (true, r.trim_start()),
                None => (false, trimmed),
            };
            let rest = rest.strip_prefix(name)?.trim_start().strip_prefix(':')?;
            let ty = rest.trim().trim_end_matches(';').trim();
            if rest.starts_with(':') || ty.is_empty() {
                return None;
            }
            Some(if secret {
                format!("secret {ty}")
            } else {
                ty.to_owned()
            })
        })
}

pub(super) fn type_of(defs: &Defs, expr: &str) -> Result<Reply, String> {
    if expr.is_empty() {
        return Err(":type needs an expression or variable".into());
    }
    let field = |ty: &str| format!(",\"type\":{}", string(ty));
    match check::typed(defs, expr) {
        Ok((value, Some(s))) => {
            let ty = shape(&s);
            with(format!("{ty} = {value}\n"), Some(value), field(&ty))
        }
        Ok((value, None)) => Err(format!(
            "`{expr}` is {value}, which has no host-visible type"
        )),
        Err(e) => match declared(defs, expr) {
            Some(ty) => with(format!("{expr}: {ty}\n"), None, field(&ty)),
            None => Err(e),
        },
    }
}

pub(super) fn asm(defs: &Defs, limits: Limits) -> Result<Reply, String> {
    let built = check::defs(defs)?;
    let module = match limits.opt {
        true => crate::certify::optimized(&built.module),
        false => built.module.clone(),
    };
    let checked = recant_mir::wf::check(&module)
        .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())?;
    let b = engine::compile(&checked, built.msize())?;
    let code = b.program.machine.prog.len();
    let layout = b.layout;
    let spills = (0..layout.vars())
        .filter(|v| matches!(layout.home(*v), Home::Word(_)))
        .count();
    let ancillas = layout.temp_slots();
    with(
        format!(
            "; PISA-T: {code} code words, {ancillas} ancillas, {spills} spills\n{}",
            b.asm
        ),
        None,
        format!(",\"code_words\":{code},\"ancillas\":{ancillas},\"spills\":{spills}"),
    )
}

pub(super) fn engine(limits: &mut Limits, arg: &str) -> Result<Reply, String> {
    if !arg.is_empty() {
        limits.engine = engine::parse(arg).ok_or(":engine expects mir or emu")?;
    }
    let name = engine::name(limits.engine);
    with(
        format!("engine: {name}\n"),
        None,
        format!(",\"engine\":\"{name}\""),
    )
}

pub(super) fn roundtrip(
    defs: &Defs,
    store: &Store,
    stmt: Option<&str>,
    limits: Limits,
) -> Result<Reply, String> {
    let p = exec::prepare(defs, stmt, limits.opt)?;
    let checked = p.checked()?;
    let runner = Runner::new(&checked, p.built.msize(), limits)?;
    let start = p.flat(store);
    let fwd = runner
        .go(&start, Dir::Forward)
        .map_err(|e| format!("roundtrip: the forward run failed: {e}"))?;
    let (back, why) = match runner.go(&fwd.words, Dir::Backward) {
        Ok(b) if b.words == start => (Some(b.steps), None),
        Ok(b) => (
            Some(b.steps),
            Some("the backward run did not restore the start store".to_string()),
        ),
        Err(e) => (None, Some(format!("the backward run failed: {e}"))),
    };
    let (name, unit) = (engine::name(limits.engine), engine::unit(limits.engine));
    let backward = back.map_or("stopped".into(), |n| format!("{n} {unit}"));
    let verdict = if why.is_none() { "PASS" } else { "FAIL" };
    let mut text = format!(
        "roundtrip {verdict} ({name}, forward {} {unit}, backward {backward}, burns {})",
        fwd.steps, fwd.burns
    );
    text += &why.as_ref().map_or(String::new(), |w| format!(": {w}"));
    text += "\n";
    text += &render::diff(store, &p.unflat(store, &fwd.words));
    text += &render::output(&fwd.output);
    let output: Vec<String> = fwd.output.iter().map(u32::to_string).collect();
    let fields = format!(
        ",\"engine\":\"{name}\",\"forward_steps\":{},\"backward_steps\":{},\"burns\":{},\"roundtrip_ok\":{},\"reason\":{},\"output\":[{}]",
        fwd.steps,
        back.map_or("null".into(), |n| n.to_string()),
        fwd.burns,
        why.is_none(),
        why.as_deref().map_or("null".into(), string),
        output.join(",")
    );
    with(text, None, fields)
}
