//! Compiler check and static `recant-mir::cost` inference for `recant doc`.

use crate::cost;
use crate::doc::CostDoc;
use crate::doc_cache::DocCache;
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_ast::contracts::Contracted;
use recant_energy::Params;
use recant_mir::cost::{Events, infer};
use recant_mir::lower::{lower_contracted, lower_mapped};
use recant_syntax::contracts::{self, ParseFileOptions};
use recant_syntax::doc_surface::DocSurface;
use recant_syntax::manifest::Manifest;
use std::path::Path;

pub(crate) fn check_and_cost(
    raw: &Path,
    label: &str,
    src: &str,
    manifest: Option<Option<Manifest>>,
    cache: &mut DocCache,
) -> Result<(Contracted, Costed, DocSurface), Exit> {
    let stub = crate::source_entry::library_stub(src);
    let parsed = {
        let read = |p: &Path| cache.read(p);
        let has_virtual = |p: &Path| cache.contains(p);
        let opts = ParseFileOptions {
            read: &read,
            has_virtual: Some(&has_virtual),
            manifest,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: true,
            library_stub: stub,
            keep_orig_err: true,
        };
        contracts::parse_file_configured_cached(
            raw,
            src,
            &opts,
            cache.manifests(),
            cache.bad_manifests(),
        )
    };
    let parsed = match parsed {
        Ok(parsed) => {
            cache.merge(&parsed.imports);
            parsed
        }
        Err(err) => {
            cache.merge(&err.imports);
            stages::report(label, &err.diagnostics, src);
            return Err(Exit::Diagnostics);
        }
    };
    let owned = match (parsed.used_stub, stub) {
        (true, Some(stub)) => format!("{src}{stub}"),
        _ => src.to_string(),
    };
    let contracted = parsed.contracted;
    let surface = parsed
        .doc_surface
        .ok_or_else(|| fail(Exit::Internal, format!("{label}: could not build CST")))?;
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
        surface,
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
