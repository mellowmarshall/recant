//! Compiler check and static `recant-mir::cost` inference for `recant doc`.

use crate::cost;
use crate::doc::CostDoc;
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_ast::contracts::Contracted;
use recant_energy::Params;
use recant_mir::cost::{Events, infer};
use recant_mir::lower::{lower_contracted, lower_mapped};
use recant_syntax::contracts;
use std::path::Path;

pub(crate) fn check_and_cost(
    raw: &Path,
    label: &str,
    src: &str,
) -> Result<(Contracted, Costed), Exit> {
    let (contracted, owned) = match contracts::parse_file(raw, src) {
        Ok(c) => Ok((c, src.to_string())),
        Err(orig_ds) => {
            if let Some(stub) = crate::source_entry::library_stub(src) {
                let mut stubbed = src.to_string();
                stubbed.push_str(stub);
                match contracts::parse_file(raw, &stubbed) {
                    Ok(c) => Ok((c, stubbed)),
                    Err(_) => Err(orig_ds),
                }
            } else {
                Err(orig_ds)
            }
        }
    }
    .map_err(|ds| {
        stages::report(label, &ds, src);
        Exit::Diagnostics
    })?;
    let (module, map) = lower_contracted(&contracted).map_err(|ds| {
        stages::report(label, &ds, src);
        Exit::Diagnostics
    })?;
    let ds = stages::checked(&module, |c| Ok(recant_mir::park::diagnostics(c, &map)))?;
    if !ds.is_empty() {
        stages::report(label, &ds, src);
        return Err(Exit::Diagnostics);
    }
    Ok((
        contracted,
        Costed::new(label.to_string(), module, Some((owned, map))),
    ))
}

pub(crate) fn proc_cost(
    name: &str,
    declaration: recant_ast::span::Span,
    contracted: &Contracted,
    costed: &Costed,
    params: &Params,
) -> Result<Option<CostDoc>, Exit> {
    let matching: Vec<_> = costed
        .procs()
        .filter(|(_, mir)| {
            *mir == name
                || contracted.origins.get(*mir).is_some_and(|o| o == name)
                || contracted
                    .program
                    .procs
                    .iter()
                    .any(|p| p.name.text == *mir && p.name.span == declaration)
        })
        .collect();
    if !matching.is_empty() {
        let mut worst = [0u64; 6];
        for (pid, _) in matching {
            match costed.costs.of(pid) {
                Ok(ev) => {
                    for (dst, src) in worst.iter_mut().zip(ev.0) {
                        *dst = (*dst).max(src);
                    }
                }
                Err(u) => {
                    return Ok(Some(CostDoc::Unbounded {
                        reason: format!(
                            "{}: {}",
                            costed.place(pid, u.site()),
                            u.reason(&costed.module)
                        ),
                    }));
                }
            }
        }
        return priced_doc(params, Events(worst)).map(Some);
    }
    if let Some(c) = contracted.contracts.iter().find(|c| c.proc.text == name)
        && let Ok(subj) = contracted.subject(c)
        && let Ok((m, _)) = lower_mapped(&subj.program)
    {
        return match infer(&m).of(None) {
            Ok(ev) => priced_doc(params, *ev).map(Some),
            Err(u) => Ok(Some(CostDoc::Unbounded {
                reason: u.reason(&m).to_string(),
            })),
        };
    }
    Ok(None)
}

fn priced_doc(params: &Params, ev: Events) -> Result<CostDoc, Exit> {
    let (r, label) = cost::priced(params, &ev).map_err(|e| fail(Exit::Usage, e))?;
    let [data, bits, _, parks, memory, control] = ev.0;
    let counts = [
        ("forward", data),
        ("uncompute", 0),
        ("burn", bits / recant_energy::WORD_BITS),
        ("park", parks),
        ("memory", memory),
        ("control", control),
    ];
    let tier = if data == 0 {
        None
    } else {
        let estimate = recant_energy::estimate(params, &counts, "forward", None)
            .map_err(|e| fail(Exit::Usage, e))?;
        crate::analyze::tier(&estimate).map(|(tier, _, _)| tier.name())
    };
    Ok(CostDoc::Bounded {
        tier,
        events: ev.0,
        aj_lo: r.lo,
        aj_hi: r.hi,
        label,
    })
}
