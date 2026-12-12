use crate::const_expr::ConstValue;
use crate::const_fn_array_combinators::{grid, grid_error, pack};
use crate::const_fn_check::ExprType;
use crate::const_record_reads::elements;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::sync::Arc;

const METHOD: &str = "transpose";

fn nested(row: &ConstValue) -> bool {
    matches!(row, ConstValue::Array(..) | ConstValue::RecordArray(_))
}

pub(crate) fn byte_string(row: &ConstValue) -> bool {
    matches!(row, ConstValue::Bytes(_))
}

pub(crate) fn eval(receiver: &ConstValue, span: Span) -> Result<ConstValue, Diagnostic> {
    let (grid, item) = grid(METHOD, receiver, span)?;
    let width = grid[0].len();
    if grid.iter().any(|row| row.len() != width) {
        return Err(grid_error(METHOD, span));
    }
    let columns = (0..width)
        .map(|at| {
            let column = grid.iter().map(|row| row[at].clone()).collect();
            pack(column, &item, METHOD, span)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let column = match columns.first() {
        Some(ConstValue::Array(ty, _, dims)) => Some((*ty, dims.clone())),
        _ => None,
    };
    pack(columns, &column, METHOD, span)
}

pub(crate) fn symbolic(receiver: &ConstValue, span: Span) -> Result<ExprType, Diagnostic> {
    let open = |item: &Arc<ConstValue>, length: &Option<String>| {
        ConstValue::SymbolicArray(item.clone(), length.clone())
    };
    Ok(ExprType::Aggregate(match receiver {
        ConstValue::SymbolicArray(row, rows) => match &**row {
            ConstValue::SymbolicArray(item, columns) => open(&Arc::new(open(item, rows)), columns),
            row if nested(row) => {
                let columns = elements(row, span)?
                    .into_iter()
                    .map(|item| open(&Arc::new(item), rows))
                    .collect();
                pack(columns, &None, METHOD, span)?
            }
            _ => return Err(grid_error(METHOD, span)),
        },
        ConstValue::RecordArray(rows) if rows.iter().any(byte_string) => {
            return Ok(ExprType::Unknown);
        }
        ConstValue::RecordArray(rows) => match rows.first() {
            Some(ConstValue::SymbolicArray(item, columns)) => {
                let column = pack(vec![(**item).clone(); rows.len()], &None, METHOD, span)?;
                open(&Arc::new(column), columns)
            }
            _ => return Err(grid_error(METHOD, span)),
        },
        _ => return Err(grid_error(METHOD, span)),
    }))
}
