//! The matcher's reading of one node at a time ([`Matcher`]): the one
//! reader of a value, a node's inputs, its per-tensor scales and zero
//! points, the `DequantizeLinear`'d constants it reads, and 2-D weights.
//! [`crate::graph`] walks the chain with it.

use crate::ImportError;
use crate::graph::QParams;
use crate::proto::{Graph, Node};
use crate::tensor::{INT8, INT32, Tensor, UINT8};
use std::collections::{HashMap, HashSet};

/// Weights as `n` rows of `k`: `(w, n, k)`.
pub(crate) type Rows = (Vec<i32>, usize, usize);

/// A node's name, or its op and output when it has none.
pub(crate) fn label(n: &Node) -> String {
    match n.name.is_empty() {
        true => format!("{}({})", n.op, n.outputs.first().map_or("", String::as_str)),
        false => n.name.clone(),
    }
}

/// A node's one output (`wellformed::nodes` checked it has exactly one).
pub(crate) fn output(n: &Node) -> Result<&str, ImportError> {
    match n.outputs.first().filter(|o| !o.is_empty()) {
        Some(o) => Ok(o),
        None => refuse(format!("{} has no output", label(n))),
    }
}

/// A refusal of the chain.
pub(crate) fn refuse<T>(why: String) -> Result<T, ImportError> {
    Err(ImportError::Graph(why))
}

/// A refused attribute.
pub(crate) fn attr(n: &Node, attribute: &str, why: &'static str) -> ImportError {
    ImportError::Attribute {
        node: label(n),
        attribute: attribute.to_string(),
        why,
    }
}

/// The graph, its initializers and readers by name, and which nodes the
/// chain has taken.
pub(crate) struct Matcher<'g> {
    /// The graph.
    pub(crate) g: &'g Graph,
    /// The initializers by name.
    pub(crate) inits: HashMap<&'g str, &'g Tensor>,
    /// The nodes reading each value.
    pub(crate) users: HashMap<&'g str, Vec<usize>>,
    /// The node producing each value.
    producers: HashMap<&'g str, usize>,
    /// The nodes the chain has taken.
    pub(crate) used: Vec<bool>,
    /// The edges put aside: a value and a node reading it, which the chain
    /// takes later from the node's other input (a residual `Add`'s skip).
    deferred: HashSet<(&'g str, usize)>,
}

impl<'g> Matcher<'g> {
    /// A matcher of `g`, with no node taken.
    pub(crate) fn new(g: &'g Graph) -> Matcher<'g> {
        let mut users: HashMap<&'g str, Vec<usize>> = HashMap::new();
        let mut producers: HashMap<&'g str, usize> = HashMap::with_capacity(g.nodes.len());
        for (i, n) in g.nodes.iter().enumerate() {
            for v in n.inputs.iter().filter(|v| !v.is_empty()) {
                users.entry(v.as_str()).or_default().push(i);
            }
            if let Some(o) = n.outputs.first().filter(|o| !o.is_empty()) {
                producers.entry(o.as_str()).or_insert(i);
            }
        }
        Matcher {
            g,
            inits: g
                .initializers
                .iter()
                .map(|t| (t.name.as_str(), t))
                .collect(),
            users,
            producers,
            used: vec![false; g.nodes.len()],
            deferred: HashSet::new(),
        }
    }

    /// The nodes reading `value`, but for the edges put aside.
    pub(crate) fn live(&self, value: &str) -> Vec<usize> {
        let Some((&key, all)) = self.users.get_key_value(value) else {
            return Vec::new();
        };
        if self.deferred.is_empty() {
            return all.clone();
        }
        all.iter()
            .copied()
            .filter(|i| !self.deferred.contains(&(key, *i)))
            .collect()
    }

    /// Put aside node `node`'s reading of `value`.
    pub(crate) fn defer(&mut self, value: &'g str, node: usize) {
        self.deferred.insert((value, node));
    }

    /// The initializer `name`.
    pub(crate) fn init(&self, name: &str) -> Result<&'g Tensor, ImportError> {
        match self.inits.get(name) {
            Some(t) => Ok(t),
            None => refuse(format!("{name:?} is not an initializer")),
        }
    }

    /// The one node reading `value` (the edges put aside left out), marked
    /// taken.
    pub(crate) fn sole(&mut self, value: &str) -> Result<&'g Node, ImportError> {
        let Some((&key, all)) = self.users.get_key_value(value) else {
            return refuse(format!("nothing reads {value:?}"));
        };
        let (count, first) = if self.deferred.is_empty() {
            (all.len(), all.first().copied().unwrap_or(0))
        } else {
            let (mut count, mut first) = (0usize, 0usize);
            for &i in all {
                if !self.deferred.contains(&(key, i)) {
                    if count == 0 {
                        first = i;
                    }
                    count += 1;
                }
            }
            (count, first)
        };
        match count {
            1 if !self.used[first] => {
                self.used[first] = true;
                Ok(&self.g.nodes[first])
            }
            n if n > 1 => refuse(format!("{value:?} has {n} readers")),
            _ => refuse(format!("nothing reads {value:?}")),
        }
    }

    /// Input `i` of `n`.
    pub(crate) fn arg(&self, n: &'g Node, i: usize) -> Result<&'g str, ImportError> {
        match n.inputs.get(i).filter(|s| !s.is_empty()) {
            Some(s) => Ok(s),
            None => refuse(format!("{} has no input {i}", label(n))),
        }
    }

    /// A scale: one finite, positive `f32`.
    pub(crate) fn scale(&self, name: &str) -> Result<f32, ImportError> {
        let t = self.init(name)?;
        match t.floats()?.as_slice() {
            [s] if s.is_finite() && *s > 0.0 => Ok(*s),
            [_] => refuse(format!("scale {name:?} is not finite and positive")),
            v => Err(ImportError::PerChannel {
                tensor: name.to_string(),
                len: v.len(),
            }),
        }
    }

    /// A zero point of type `dtype` at input `i`: one element, or 0 when a
    /// `DequantizeLinear` leaves it out.
    pub(crate) fn zero(&self, n: &'g Node, i: usize, dtype: i32) -> Result<i32, ImportError> {
        let Some(name) = n.inputs.get(i).filter(|s| !s.is_empty()) else {
            return match n.op == "DequantizeLinear" {
                true => Ok(0),
                false => Err(ImportError::Dtype {
                    tensor: format!("{}.zero_point", label(n)),
                    dtype: UINT8,
                }),
            };
        };
        let t = self.init(name)?;
        if t.dtype != dtype {
            return Err(ImportError::Dtype {
                tensor: name.clone(),
                dtype: t.dtype,
            });
        }
        match t.ints()?.as_slice() {
            [z] => Ok(*z as i32),
            v => Err(ImportError::PerChannel {
                tensor: name.clone(),
                len: v.len(),
            }),
        }
    }

    /// A `QuantizeLinear` or `DequantizeLinear`'s int8 per-tensor params.
    pub(crate) fn qdq(&self, n: &'g Node) -> Result<QParams, ImportError> {
        for a in &n.attrs {
            let extra = a.other || a.f.is_some() || a.s.is_some() || !a.ints.is_empty();
            let ok = match a.name.as_str() {
                "axis" | "saturate" => true,
                "block_size" => a.i.unwrap_or(0) == 0,
                "output_dtype" => matches!(a.i.unwrap_or(0), 0 | 3),
                _ => false,
            };
            if extra || !ok {
                return Err(attr(n, &a.name, "not a per-tensor int8 quantization"));
            }
        }
        self.qdq_at(n, 1)
    }

    /// The params at inputs `i` (scale) and `i + 1` (int8 zero point).
    pub(crate) fn qdq_at(&self, n: &'g Node, i: usize) -> Result<QParams, ImportError> {
        Ok(QParams {
            scale: self.scale(self.arg(n, i)?)?,
            zero: self.zero(n, i + 1, INT8)?,
        })
    }

    /// The `DequantizeLinear` of an initializer that gives `value`: the
    /// initializer (of type `dtype`), its scale and zero point.
    pub(crate) fn constant(
        &mut self,
        value: &str,
        dtype: i32,
    ) -> Result<(Tensor, f32, i32), ImportError> {
        let i = self.producers.get(value).copied();
        let Some(i) = i.filter(|i| self.g.nodes[*i].op == "DequantizeLinear") else {
            return refuse(format!(
                "{value:?} is not a DequantizeLinear of an initializer"
            ));
        };
        let n = &self.g.nodes[i];
        self.used[i] = true;
        self.qdq_attrs(n)?;
        let t = self.init(self.arg(n, 0)?)?;
        if t.dtype != dtype {
            return Err(ImportError::Dtype {
                tensor: t.name.clone(),
                dtype: t.dtype,
            });
        }
        let scale = self.scale(self.arg(n, 1)?)?;
        let zero = self.zero(n, 2, dtype)?;
        Ok((t.clone(), scale, zero))
    }

    /// A constant `DequantizeLinear`'s attributes: per tensor only.
    fn qdq_attrs(&self, n: &'g Node) -> Result<(), ImportError> {
        for a in &n.attrs {
            let extra = a.other || a.f.is_some() || a.s.is_some() || !a.ints.is_empty();
            let ok = match a.name.as_str() {
                "axis" => true,
                "block_size" => a.i.unwrap_or(0) == 0,
                _ => false,
            };
            if extra || !ok {
                return Err(attr(n, &a.name, "not a per-tensor dequantization"));
            }
        }
        Ok(())
    }
}

/// An int8 tensor.
pub(crate) fn int8(t: &Tensor) -> Result<&Tensor, ImportError> {
    match t.dtype == INT8 {
        true => Ok(t),
        false => Err(ImportError::Dtype {
            tensor: t.name.clone(),
            dtype: t.dtype,
        }),
    }
}

/// An int32 bias of `n` values.
pub(crate) fn bias(t: &Tensor, n: usize) -> Result<Vec<i32>, ImportError> {
    if t.dtype != INT32 || t.dims != [n as i64] {
        return Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        });
    }
    Ok(t.ints()?.into_iter().map(|b| b as i32).collect())
}

pub(crate) fn bias_dense(t: &Tensor, n: usize) -> Result<Vec<i32>, ImportError> {
    if t.dtype != INT32 || (t.dims != [n as i64] && t.dims != [1, n as i64]) {
        return Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        });
    }
    Ok(t.ints()?.into_iter().map(|b| b as i32).collect())
}

/// A 2-D weight as `n` rows of `k`; `nk` says the tensor is `[n, k]`
/// (else `[k, n]`).
pub(crate) fn weights(t: &Tensor, nk: bool) -> Result<Rows, ImportError> {
    let (r, c) = match t.dims.as_slice() {
        [r, c] if *r > 0 && *c > 0 => (*r as usize, *c as usize),
        _ => {
            return Err(ImportError::Shape {
                tensor: t.name.clone(),
                dims: t.dims.clone(),
            });
        }
    };
    let v = t.ints()?;
    let (n, k) = if nk { (r, c) } else { (c, r) };
    let at = |j: usize, i: usize| if nk { v[j * c + i] } else { v[i * c + j] };
    let w = (0..n)
        .flat_map(|j| (0..k).map(move |i| at(j, i) as i32))
        .collect();
    Ok((w, n, k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Attr;
    use crate::tensor::{Data, FLOAT};

    fn scalar_f32(name: &str, v: f32) -> Tensor {
        Tensor {
            name: name.to_string(),
            dims: Vec::new(),
            dtype: FLOAT,
            data: Data::Floats(vec![v.to_bits()]),
        }
    }

    fn scalar_i8(name: &str, v: i64) -> Tensor {
        Tensor {
            name: name.to_string(),
            dims: Vec::new(),
            dtype: INT8,
            data: Data::Int32(vec![v]),
        }
    }

    fn dq_graph(attrs: Vec<Attr>) -> Graph {
        Graph {
            name: "dq_graph".into(),
            nodes: vec![Node {
                inputs: vec!["w_q".into(), "w_s".into(), "w_z".into()],
                outputs: vec!["wd".into()],
                name: "dq_w".into(),
                op: "DequantizeLinear".into(),
                domain: String::new(),
                attrs,
            }],
            initializers: vec![
                scalar_i8("w_q", 3),
                scalar_f32("w_s", 0.25),
                scalar_i8("w_z", 0),
            ],
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    #[test]
    fn qdq_attrs_rejects_unknown_and_typed_attributes() {
        let ok_cases = [
            Attr {
                name: "axis".into(),
                i: Some(1),
                ..Attr::default()
            },
            Attr {
                name: "axis".into(),
                ..Attr::default()
            },
            Attr {
                name: "block_size".into(),
                i: Some(0),
                ..Attr::default()
            },
            Attr {
                name: "block_size".into(),
                ..Attr::default()
            },
        ];
        for a in ok_cases {
            let g = dq_graph(vec![a]);
            let mut mt = Matcher::new(&g);
            assert!(mt.constant("wd", INT8).is_ok());
        }
        let bad_cases = [
            Attr {
                name: "custom".into(),
                s: Some("x".into()),
                ..Attr::default()
            },
            Attr {
                name: "custom".into(),
                i: Some(0),
                ..Attr::default()
            },
            Attr {
                name: "custom".into(),
                f: Some(1.0),
                ..Attr::default()
            },
            Attr {
                name: "custom".into(),
                ints: vec![1],
                ..Attr::default()
            },
            Attr {
                name: "custom".into(),
                other: true,
                ..Attr::default()
            },
            Attr {
                name: "axis".into(),
                s: Some("bad".into()),
                ..Attr::default()
            },
            Attr {
                name: "block_size".into(),
                i: Some(32),
                ..Attr::default()
            },
        ];
        for a in bad_cases {
            let want = a.name.clone();
            let g = dq_graph(vec![a]);
            let mut mt = Matcher::new(&g);
            let err = mt.constant("wd", INT8).expect_err("refused");
            assert!(matches!(
                err,
                ImportError::Attribute { attribute, .. } if attribute == want
            ));
        }
        let typed = dq_graph(vec![Attr {
            name: "axis".into(),
            f: Some(1.0),
            ..Attr::default()
        }]);
        let mt = Matcher::new(&typed);
        let qerr = mt.qdq(&typed.nodes[0]).expect_err("refused");
        assert!(matches!(qerr, ImportError::Attribute { .. }));
    }

    #[test]
    fn deferred_edges_and_producers_lookup() {
        let mut g = dq_graph(Vec::new());
        for (name, out) in [("n1", "y1"), ("n2", "y2")] {
            g.nodes.push(Node {
                inputs: vec!["wd".into()],
                outputs: vec![out.into()],
                name: name.into(),
                op: "Relu".into(),
                domain: String::new(),
                attrs: Vec::new(),
            });
        }
        let mut mt = Matcher::new(&g);
        assert_eq!(mt.live("wd"), [1, 2]);
        assert!(mt.sole("wd").is_err());
        assert!(mt.sole("missing").is_err());
        mt.defer(&g.nodes[0].outputs[0], 1);
        assert_eq!(mt.live("wd"), [2]);
        assert_eq!(mt.sole("wd").expect("sole").name, "n2");
        assert!(mt.sole("wd").is_err());
        mt.defer(&g.nodes[0].outputs[0], 2);
        assert!(mt.live("wd").is_empty());
        assert!(mt.sole("wd").is_err());
        assert!(mt.constant("missing", INT8).is_err());
        assert!(mt.constant("y1", INT8).is_err());
        assert!(mt.constant("wd", INT8).is_ok());
    }
}
