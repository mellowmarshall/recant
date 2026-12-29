#![doc = "Boolean forward and reverse evaluation of each bijective R4LAL-2W cell."]

use crate::r4lal::{R4lalCell, R4lalCellKind};

pub(crate) fn eval_cell_forward(cell: &R4lalCell, vals: &mut [bool]) {
    match cell.kind {
        R4lalCellKind::Buf => vals[cell.outputs[0]] = vals[cell.inputs[0]],
        R4lalCellKind::Inv => vals[cell.outputs[0]] = !vals[cell.inputs[0]],
        R4lalCellKind::Swap => {
            vals[cell.outputs[0]] = vals[cell.inputs[1]];
            vals[cell.outputs[1]] = vals[cell.inputs[0]];
        }
        R4lalCellKind::Cnot => {
            let c = vals[cell.inputs[0]];
            let t = vals[cell.inputs[1]];
            vals[cell.outputs[0]] = c;
            vals[cell.outputs[1]] = c ^ t;
        }
        R4lalCellKind::Toffoli => {
            let c1 = vals[cell.inputs[0]];
            let c2 = vals[cell.inputs[1]];
            let t = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = c1;
            vals[cell.outputs[1]] = c2;
            vals[cell.outputs[2]] = t ^ (c1 && c2);
        }
        R4lalCellKind::Fredkin => {
            let c = vals[cell.inputs[0]];
            let a = vals[cell.inputs[1]];
            let b = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = c;
            vals[cell.outputs[1]] = if c { b } else { a };
            vals[cell.outputs[2]] = if c { a } else { b };
        }
        R4lalCellKind::CuccaroMaj => {
            let a = vals[cell.inputs[0]];
            let b = vals[cell.inputs[1]];
            let c = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = (a && b) || (a && c) || (b && c);
            vals[cell.outputs[1]] = a ^ b;
            vals[cell.outputs[2]] = a ^ c;
        }
        R4lalCellKind::CuccaroUma => {
            let m = vals[cell.inputs[0]];
            let ab = vals[cell.inputs[1]];
            let ac = vals[cell.inputs[2]];
            let a = m ^ (ab && ac);
            vals[cell.outputs[0]] = a;
            vals[cell.outputs[1]] = a ^ ab ^ ac;
            vals[cell.outputs[2]] = a ^ ac;
        }
        R4lalCellKind::Mux => {
            let s = vals[cell.inputs[0]];
            let a = vals[cell.inputs[1]];
            let b = vals[cell.inputs[2]];
            vals[cell.outputs[0]] = s;
            vals[cell.outputs[1]] = if s { b } else { a };
            vals[cell.outputs[2]] = a ^ b;
        }
    }
}

pub(crate) fn eval_cell_reverse(cell: &R4lalCell, vals: &mut [bool]) {
    match cell.kind {
        R4lalCellKind::Buf => vals[cell.inputs[0]] = vals[cell.outputs[0]],
        R4lalCellKind::Inv => vals[cell.inputs[0]] = !vals[cell.outputs[0]],
        R4lalCellKind::Swap => {
            vals[cell.inputs[0]] = vals[cell.outputs[1]];
            vals[cell.inputs[1]] = vals[cell.outputs[0]];
        }
        R4lalCellKind::Cnot => {
            let c = vals[cell.outputs[0]];
            let to = vals[cell.outputs[1]];
            vals[cell.inputs[0]] = c;
            vals[cell.inputs[1]] = c ^ to;
        }
        R4lalCellKind::Toffoli => {
            let c1 = vals[cell.outputs[0]];
            let c2 = vals[cell.outputs[1]];
            let to = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = c1;
            vals[cell.inputs[1]] = c2;
            vals[cell.inputs[2]] = to ^ (c1 && c2);
        }
        R4lalCellKind::Fredkin => {
            let c = vals[cell.outputs[0]];
            let ao = vals[cell.outputs[1]];
            let bo = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = c;
            vals[cell.inputs[1]] = if c { bo } else { ao };
            vals[cell.inputs[2]] = if c { ao } else { bo };
        }
        R4lalCellKind::CuccaroMaj => {
            let maj = vals[cell.outputs[0]];
            let ab = vals[cell.outputs[1]];
            let ac = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = maj ^ (ab && ac);
            vals[cell.inputs[1]] = maj ^ (ab && !ac);
            vals[cell.inputs[2]] = maj ^ (!ab && ac);
        }
        R4lalCellKind::CuccaroUma => {
            let a = vals[cell.outputs[0]];
            let sum = vals[cell.outputs[1]];
            let c = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = if a == c { a } else { !sum };
            vals[cell.inputs[1]] = sum ^ c;
            vals[cell.inputs[2]] = a ^ c;
        }
        R4lalCellKind::Mux => {
            let s = vals[cell.outputs[0]];
            let q = vals[cell.outputs[1]];
            let d = vals[cell.outputs[2]];
            vals[cell.inputs[0]] = s;
            vals[cell.inputs[1]] = q ^ (s && d);
            vals[cell.inputs[2]] = q ^ (!s && d);
        }
    }
}
