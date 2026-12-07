//! JSON rendering for `recant doc --json`.

use crate::doc::{
    ArrayDoc, BudgetDoc, ConstAssertDoc, ConstDoc, ConstFnDoc, CostDoc, DocSet, FieldDoc,
    GlobalDoc, ImportDoc, LoopDoc, ModuleDoc, ParamDoc, ProcDoc, StructDoc,
};
use recant_mir::cost::CLASSES;
use recant_syntax::render::string;

pub(crate) fn render(set: &DocSet) -> String {
    let mods: Vec<String> = set.modules.iter().map(module_json).collect();
    format!(
        "{{\"label\":{},\"modules\":[{}]}}\n",
        string(&set.label),
        mods.join(",")
    )
}

fn opt_str(s: Option<&str>) -> String {
    s.map_or_else(|| "null".into(), string)
}

fn module_json(m: &ModuleDoc) -> String {
    let imports: Vec<String> = m.imports.iter().map(import_json).collect();
    let aliases: Vec<String> = m.aliases.iter().map(const_json).collect();
    let consts: Vec<String> = m.consts.iter().map(const_json).collect();
    let structs: Vec<String> = m.structs.iter().map(struct_json).collect();
    let enums: Vec<String> = m
        .enums
        .iter()
        .map(|e| {
            let variants = e
                .variants
                .iter()
                .map(|variant| string(variant))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"name\":{},\"signature\":{},\"variants\":[{}],\"doc\":{},\"line\":{}}}",
                string(&e.name),
                string(&e.signature),
                variants,
                opt_str(e.doc.as_deref()),
                e.line,
            )
        })
        .collect();
    let arrays: Vec<String> = m.arrays.iter().map(array_json).collect();
    let globals: Vec<String> = m.globals.iter().map(global_json).collect();
    let procs: Vec<String> = m.procs.iter().map(proc_json).collect();
    let const_fns: Vec<String> = m.const_fns.iter().map(const_fn_json).collect();
    let asserts: Vec<String> = m.const_asserts.iter().map(const_assert_json).collect();
    format!(
        "{{\"path\":{},\"title\":{},\"doc\":{},\"edition\":{},\"imports\":[{}],\"consts\":[{}],\"type_aliases\":[{}],\"structs\":[{}],\"enums\":[{}],\"arrays\":[{}],\"globals\":[{}],\"const_fns\":[{}],\"const_asserts\":[{}],\"procedures\":[{}]}}",
        string(&m.path),
        string(&m.title),
        opt_str(m.doc.as_deref()),
        opt_str(m.edition.as_deref()),
        imports.join(","),
        consts.join(","),
        aliases.join(","),
        structs.join(","),
        enums.join(","),
        arrays.join(","),
        globals.join(","),
        const_fns.join(","),
        asserts.join(","),
        procs.join(",")
    )
}

fn import_json(i: &ImportDoc) -> String {
    format!(
        "{{\"raw\":{},\"alias\":{},\"target\":{}}}",
        string(&i.raw),
        opt_str(i.alias.as_deref()),
        opt_str(i.target.as_deref())
    )
}

fn const_json(c: &ConstDoc) -> String {
    format!(
        "{{\"name\":{},\"expr\":{},\"value\":{},\"doc\":{},\"line\":{}}}",
        string(&c.name),
        string(&c.expr),
        opt_str(c.value.as_deref()),
        opt_str(c.doc.as_deref()),
        c.line
    )
}

fn const_fn_json(f: &ConstFnDoc) -> String {
    format!(
        "{{\"name\":{},\"signature\":{},\"doc\":{},\"line\":{}}}",
        string(&f.name),
        string(&f.signature),
        opt_str(f.doc.as_deref()),
        f.line
    )
}

fn const_assert_json(a: &ConstAssertDoc) -> String {
    format!(
        "{{\"expr\":{},\"message\":{},\"doc\":{},\"line\":{}}}",
        string(&a.expr),
        opt_str(a.message.as_deref()),
        opt_str(a.doc.as_deref()),
        a.line
    )
}

fn struct_json(s: &StructDoc) -> String {
    let fields: Vec<String> = s.fields.iter().map(field_json).collect();
    format!(
        "{{\"name\":{},\"signature\":{},\"fields\":[{}],\"doc\":{},\"line\":{}}}",
        string(&s.name),
        string(&s.signature),
        fields.join(","),
        opt_str(s.doc.as_deref()),
        s.line
    )
}

fn field_json(f: &FieldDoc) -> String {
    format!(
        "{{\"name\":{},\"type\":{},\"secret\":{}}}",
        string(&f.name),
        string(&f.ty),
        f.secret
    )
}

fn array_json(a: &ArrayDoc) -> String {
    let shape = if a.ty.starts_with('[') {
        format!(",\"type\":{}", string(&a.ty))
    } else {
        String::new()
    };
    format!(
        "{{\"name\":{},\"elem_type\":{},\"len\":{},\"secret\":{},\"doc\":{},\"line\":{}{shape}}}",
        string(&a.name),
        string(&a.elem_ty),
        string(&a.len),
        a.secret,
        opt_str(a.doc.as_deref()),
        a.line
    )
}

fn global_json(g: &GlobalDoc) -> String {
    format!(
        "{{\"name\":{},\"type\":{},\"secret\":{},\"doc\":{},\"line\":{}}}",
        string(&g.name),
        string(&g.ty),
        g.secret,
        opt_str(g.doc.as_deref()),
        g.line
    )
}

fn param_json(p: &ParamDoc) -> String {
    format!(
        "{{\"name\":{},\"type\":{},\"secret\":{}}}",
        string(&p.name),
        string(&p.ty),
        p.secret
    )
}

fn loop_json(l: &LoopDoc) -> String {
    let invs: Vec<String> = l.invariants.iter().map(|s| string(s)).collect();
    format!(
        "{{\"line\":{},\"invariants\":[{}],\"decreases\":{}}}",
        l.line,
        invs.join(","),
        opt_str(l.decreases.as_deref())
    )
}

fn budget_json(b: &BudgetDoc) -> String {
    format!("{{\"class\":{},\"limit\":{}}}", string(&b.class), b.limit)
}

fn cost_json(c: &CostDoc) -> String {
    match c {
        CostDoc::Bounded {
            tier,
            events,
            aj_lo,
            aj_hi,
            label,
        } => {
            let kv: Vec<String> = CLASSES
                .iter()
                .zip(events)
                .map(|(k, v)| format!("{}:{v}", string(k)))
                .collect();
            format!(
                "{{\"kind\":\"bounded\",\"events\":{{{}}},\"aj\":{{\"lo\":{:e},\"hi\":{:e}}},\"label\":{},\"static_tier\":{},\"tier_reference\":\"forward-count\"}}",
                kv.join(","),
                aj_lo,
                aj_hi,
                string(label),
                opt_str(*tier)
            )
        }
        CostDoc::Unbounded { reason } => {
            format!("{{\"kind\":\"unbounded\",\"reason\":{}}}", string(reason))
        }
    }
}

fn proc_json(p: &ProcDoc) -> String {
    let params: Vec<String> = p.params.iter().map(param_json).collect();
    let reqs: Vec<String> = p.requires.iter().map(|s| string(s)).collect();
    let enss: Vec<String> = p.ensures.iter().map(|s| string(s)).collect();
    let loops: Vec<String> = p.loops.iter().map(loop_json).collect();
    let deny: Vec<String> = p.deny.iter().map(|s| string(s)).collect();
    let budgets: Vec<String> = p.budgets.iter().map(budget_json).collect();
    let cost = p.cost.as_ref().map_or_else(|| "null".into(), cost_json);
    format!(
        "{{\"name\":{},\"signature\":{},\"params\":[{}],\"doc\":{},\"line\":{},\"requires\":[{}],\"ensures\":[{}],\"loops\":[{}],\"deny\":[{}],\"budgets\":[{}],\"cost\":{cost}}}",
        string(&p.name),
        string(&p.signature),
        params.join(","),
        opt_str(p.doc.as_deref()),
        p.line,
        reqs.join(","),
        enss.join(","),
        loops.join(","),
        deny.join(","),
        budgets.join(",")
    )
}
