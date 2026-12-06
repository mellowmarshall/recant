use super::{Cell, Kernel};
use recant_syntax::host_layout::Kind;

fn word_type<'a>(raw: &str, k: &'a Kernel) -> &'a str {
    let mut fields = &k.layout.globals;
    for part in raw.split('.') {
        let key = part.split('[').next().expect("field");
        let Some(field) = fields.iter().find(|f| f.name == key) else {
            return "word";
        };
        match &field.kind {
            Kind::Word(t) | Kind::Array(_, t) | Kind::MultiArray(_, t) => return t,
            Kind::Record(t) | Kind::RecordArray(_, t) => {
                fields = &k
                    .layout
                    .records
                    .iter()
                    .find(|r| r.name == *t)
                    .expect("host record")
                    .fields;
            }
        }
    }
    unreachable!("scalar cell")
}

pub(super) fn load(cell: &Cell) -> String {
    match cell {
        Cell::Zero => "0".into(),
        Cell::Word(p) => format!("Number(state.{p}) >>> 0"),
        Cell::Low(p) => format!("Number(BigInt.asUintN(32, state.{p}))"),
        Cell::High { path, .. } => format!("Number(BigInt.asUintN(64, state.{path}) >> 32n)"),
    }
}

pub(super) fn store(cell: &Cell, bank: &str, i: usize, k: &Kernel) -> String {
    let (path, value) = match cell {
        Cell::Zero | Cell::Low(_) => return String::new(),
        Cell::Word(p) => {
            let word = format!("{bank}[{i}]");
            let value = match word_type(p, k) {
                "bool" => format!("{word} !== 0"),
                "i8" => format!("({word} << 24) >> 24"),
                "i16" => format!("({word} << 16) >> 16"),
                "i32" => format!("{word} | 0"),
                "u8" => format!("{word} & 255"),
                "u16" => format!("{word} & 65535"),
                _ => word,
            };
            (p, value)
        }
        Cell::High { path, signed } => (
            path,
            format!(
                "BigInt.{}(64, BigInt({bank}[{}]) | (BigInt({bank}[{i}]) << 32n))",
                if *signed { "asIntN" } else { "asUintN" },
                i - 1
            ),
        ),
    };
    format!("state.{path} = {value};\n")
}
