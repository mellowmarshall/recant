use crate::cgen_cert::CgenError;
use crate::cgen_eval::CEval;
use crate::cgen_eval_ops::{SVal, ValTy};
use crate::cgen_expr::CExpr;
use crate::machine::Code;
use crate::smtlib::{Sort, and, app, eq, extract, ite, lit, or, sext, zext};

impl CEval<'_> {
    pub(crate) fn eval_helper(
        &mut self,
        guard: &str,
        name: &str,
        args: &[CExpr],
    ) -> Result<SVal, CgenError> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval_expr(guard, a)?);
        }
        let u32_arg = |e: &mut Self, i: usize| e.cast(vals[i].clone(), ValTy::U32);
        let u64_arg = |e: &mut Self, i: usize| e.cast(vals[i].clone(), ValTy::U64);
        match (name, vals.len()) {
            ("rc_opaque", 1) => Ok(u32_arg(self, 0)),
            ("rc_addr", 1) => {
                let a = u32_arg(self, 0);
                let oob = match &self.mem {
                    Some(m) => app("bvuge", &[&a.term, &m.size]),
                    None => "true".to_string(),
                };
                self.stop(guard, (oob, Code::Mem.lit()));
                Ok(a)
            }
            ("rc_rotl" | "rc_rotr", 2) => {
                let (h, k) = (u32_arg(self, 0), u32_arg(self, 1));
                let k5 = app("bvand", &[&k.term, &lit(32, 31)]);
                let back = app(
                    "bvand",
                    &[&app("bvsub", &[&lit(32, 32), &k5]), &lit(32, 31)],
                );
                let term = if name == "rc_rotl" {
                    app(
                        "bvor",
                        &[
                            &app("bvshl", &[&h.term, &k5]),
                            &app("bvlshr", &[&h.term, &back]),
                        ],
                    )
                } else {
                    app(
                        "bvor",
                        &[
                            &app("bvlshr", &[&h.term, &k5]),
                            &app("bvshl", &[&h.term, &back]),
                        ],
                    )
                };
                let known = h.known.zip(k.known).map(|(hv, kv)| {
                    let s = (kv as u32) & 31;
                    let r = if name == "rc_rotl" {
                        (hv as u32).rotate_left(s)
                    } else {
                        (hv as u32).rotate_right(s)
                    };
                    u64::from(r)
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            ("rc_shl" | "rc_shr", 2) => {
                let (a, b) = (u32_arg(self, 0), u32_arg(self, 1));
                let ok = app("bvult", &[&b.term, &lit(32, 32)]);
                let op = if name == "rc_shl" { "bvshl" } else { "bvlshr" };
                let term = ite(&ok, &app(op, &[&a.term, &b.term]), &lit(32, 0));
                let known = a.known.zip(b.known).map(|(av, bv)| {
                    if bv >= 32 {
                        0
                    } else if name == "rc_shl" {
                        u64::from((av as u32) << (bv as u32))
                    } else {
                        u64::from((av as u32) >> (bv as u32))
                    }
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            ("rc_sar", 2) => {
                let (a, b) = (u32_arg(self, 0), u32_arg(self, 1));
                let k = ite(
                    &app("bvult", &[&b.term, &lit(32, 31)]),
                    &b.term,
                    &lit(32, 31),
                );
                let term = app("bvashr", &[&a.term, &k]);
                let known = a.known.zip(b.known).map(|(av, bv)| {
                    let s = (bv as u32).min(31);
                    u64::from(((av as u32 as i32) >> s) as u32)
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            ("rc_div" | "rc_rem", 2) => {
                let (a, b) = (u32_arg(self, 0), u32_arg(self, 1));
                self.stop(guard, (eq(&b.term, &lit(32, 0)), Code::Assert.lit()));
                let op = if name == "rc_div" { "bvudiv" } else { "bvurem" };
                let term = app(op, &[&a.term, &b.term]);
                let known = a.known.zip(b.known).and_then(|(av, bv)| {
                    (bv != 0).then(|| {
                        if name == "rc_div" {
                            (av as u32 / bv as u32) as u64
                        } else {
                            (av as u32 % bv as u32) as u64
                        }
                    })
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            ("rc_sdiv" | "rc_srem", 2) => {
                let (a, b) = (u32_arg(self, 0), u32_arg(self, 1));
                let bad = or(&[
                    eq(&b.term, &lit(32, 0)),
                    and(&[
                        eq(&a.term, &lit(32, 0x8000_0000)),
                        eq(&b.term, &lit(32, 0xffff_ffff)),
                    ]),
                ]);
                self.stop(guard, (bad, Code::Assert.lit()));
                let op = if name == "rc_sdiv" {
                    "bvsdiv"
                } else {
                    "bvsrem"
                };
                let term = app(op, &[&a.term, &b.term]);
                let known = a.known.zip(b.known).and_then(|(av, bv)| {
                    let (sa, sb) = (av as u32 as i32, bv as u32 as i32);
                    (sb != 0 && !(sa == i32::MIN && sb == -1)).then(|| {
                        let r = if name == "rc_sdiv" {
                            sa.wrapping_div(sb)
                        } else {
                            sa.wrapping_rem(sb)
                        };
                        u64::from(r as u32)
                    })
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            ("rc_w64", 2) => {
                let (lo, hi) = (u32_arg(self, 0), u32_arg(self, 1));
                let term = self.def(Sort::Bv(64), &app("concat", &[&hi.term, &lo.term]));
                let known = lo
                    .known
                    .zip(hi.known)
                    .map(|(l, h)| (h << 32) | (l & 0xffff_ffff));
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known,
                })
            }
            ("rc_shl64" | "rc_shr64", 3) => {
                let (x, k, khi) = (u64_arg(self, 0), u32_arg(self, 1), u32_arg(self, 2));
                let ok = and(&[
                    eq(&khi.term, &lit(32, 0)),
                    app("bvult", &[&k.term, &lit(32, 64)]),
                ]);
                let op = if name == "rc_shl64" {
                    "bvshl"
                } else {
                    "bvlshr"
                };
                let term = ite(&ok, &app(op, &[&x.term, &zext(32, &k.term)]), &lit(64, 0));
                let known = x.known.zip(k.known).zip(khi.known).map(|((xv, kv), kh)| {
                    if kh != 0 || kv >= 64 {
                        0
                    } else if name == "rc_shl64" {
                        xv << (kv as u32)
                    } else {
                        xv >> (kv as u32)
                    }
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known,
                })
            }
            ("rc_sar64", 3) => {
                let (x, k, khi) = (u64_arg(self, 0), u32_arg(self, 1), u32_arg(self, 2));
                let ok = and(&[
                    eq(&khi.term, &lit(32, 0)),
                    app("bvult", &[&k.term, &lit(32, 63)]),
                ]);
                let j = ite(&ok, &zext(32, &k.term), &lit(64, 63));
                let term = app("bvashr", &[&x.term, &j]);
                let known = x.known.zip(k.known).zip(khi.known).map(|((xv, kv), kh)| {
                    let s = if kh == 0 && kv < 63 { kv as u32 } else { 63 };
                    ((xv as i64) >> s) as u64
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known,
                })
            }
            ("rc_rotl64" | "rc_rotr64", 2) => {
                let (x, k) = (u64_arg(self, 0), u32_arg(self, 1));
                let k6 = zext(32, &app("bvand", &[&k.term, &lit(32, 63)]));
                let back = app(
                    "bvand",
                    &[&app("bvsub", &[&lit(64, 64), &k6]), &lit(64, 63)],
                );
                let term = if name == "rc_rotl64" {
                    app(
                        "bvor",
                        &[
                            &app("bvshl", &[&x.term, &k6]),
                            &app("bvlshr", &[&x.term, &back]),
                        ],
                    )
                } else {
                    app(
                        "bvor",
                        &[
                            &app("bvlshr", &[&x.term, &k6]),
                            &app("bvshl", &[&x.term, &back]),
                        ],
                    )
                };
                let known = x.known.zip(k.known).map(|(xv, kv)| {
                    let s = (kv as u32) & 63;
                    if name == "rc_rotl64" {
                        xv.rotate_left(s)
                    } else {
                        xv.rotate_right(s)
                    }
                });
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known,
                })
            }
            ("rc_udiv64" | "rc_urem64" | "rc_sdiv64" | "rc_srem64", 2) => {
                let (a, b) = (u64_arg(self, 0), u64_arg(self, 1));
                let bad = if name.starts_with("rc_s") {
                    or(&[
                        eq(&b.term, &lit(64, 0)),
                        and(&[
                            eq(&a.term, &lit(64, 1u64 << 63)),
                            eq(&b.term, &lit(64, u64::MAX)),
                        ]),
                    ])
                } else {
                    eq(&b.term, &lit(64, 0))
                };
                self.stop(guard, (bad, Code::Assert.lit()));
                let op = match name {
                    "rc_udiv64" => "bvudiv",
                    "rc_urem64" => "bvurem",
                    "rc_sdiv64" => "bvsdiv",
                    _ => "bvsrem",
                };
                Ok(SVal {
                    term: app(op, &[&a.term, &b.term]),
                    ty: ValTy::U64,
                    known: None,
                })
            }
            ("rc_umulhi64" | "rc_smulhi64", 2) => {
                let (a, b) = (u64_arg(self, 0), u64_arg(self, 1));
                let ext = if name == "rc_umulhi64" { zext } else { sext };
                let p = app("bvmul", &[&ext(64, &a.term), &ext(64, &b.term)]);
                let term = self.def(Sort::Bv(64), &extract(127, 64, &p));
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known: None,
                })
            }
            _ => Err(CgenError::Unsupported(format!(
                "unsupported C helper `{name}` with {} argument(s)",
                vals.len()
            ))),
        }
    }
}
