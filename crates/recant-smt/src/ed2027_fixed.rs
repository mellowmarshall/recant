use super::ed2027_cert::obligation;
use crate::cert::{Certificate, Claim};
use crate::lift_two64_mul;
use crate::rmir::{self, Target};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, mul, sext, zext};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;

/// Format of a signed fixed-point multiply kernel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fixed {
    /// Q16.16 in one word.
    Q16,
    /// Q32.32 in two words, low word first.
    Q32,
}

impl Fixed {
    fn width(self) -> u32 {
        match self {
            Self::Q16 => 32,
            Self::Q32 => 64,
        }
    }

    fn operand_high(self, words: &[String]) -> String {
        match self {
            Self::Q16 => app("bvashr", &[&words[0], &lit(32, 31)]),
            Self::Q32 => words[1].clone(),
        }
    }

    fn pair(self, words: &[String]) -> String {
        match self {
            Self::Q16 => words[0].clone(),
            Self::Q32 => app("concat", &[&words[1], &words[0]]),
        }
    }
}

/// Check `out ^= qmul(a, b)` in store order `a, b, out`. Both operands
/// and the XOR destination range over their entire raw representations.
pub fn qmul(c: &Checked, format: Fixed) -> Result<Certificate, String> {
    let w = format.width();
    let n = (w / 32) as usize;
    if c.module().vars.len() != 3 * n {
        return Err(format!("expected three {w}-bit values in a, b, out order"));
    }
    let mut s = Script::new();
    let x: Vec<_> = (0..3 * n)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let r = rmir::encode(&mut s, c, Target::Main, Dir::Forward, &x).map_err(|e| e.to_string())?;
    let (a, b) = (format.pair(&x), format.pair(&x[n..]));
    let f = w / 2;
    let product = if w == 32 {
        mul(64, &sext(w, &a), &sext(w, &b))
    } else {
        app("bvmul", &[&sext(w, &a), &sext(w, &b)])
    };
    let bias = s.define("round_bias", Sort::Bv(2 * w), &lit(2 * w, 1 << (f - 1)));
    let rounded = spec(w, &product, &bias);
    let expected = app("bvxor", &[&format.pair(&x[2 * n..]), &rounded]);
    let mut claims = vec![r.ok, eq(&format.pair(&r.store[2 * n..]), &expected)];
    claims.extend((0..2 * n).map(|i| eq(&r.store[i], &x[i])));
    let (al, bl) = (&x[0], &x[n]);
    let (ah, bh) = (format.operand_high(&x), format.operand_high(&x[n..]));
    let mut lemmas = vec![product_lemma(), rounding_lemma(w)];
    s.assert(&product_fact(al, &ah, bl, &bh));
    if w == 64 {
        s.assert(&signed_low(&a, &b, &mul(64, &a, &b)));
        let mut t = Script::new();
        let u = t.declare("u", Sort::Bv(64));
        let v = t.declare("v", Sort::Bv(64));
        let low = signed_low(&u, &v, &app("bvmul", &[&u, &v]));
        lemmas.push(obligation(
            t,
            Claim::Spec,
            "signed product low half",
            vec![u, v],
            &low,
        ));
    }
    let mid = middle(&high_column(al, bl), al, &ah, bl, &bh);
    s.assert(&rounding_fact(w, &product, &mid, &mul(32, al, bl)));
    let mut cert = obligation(s, Claim::Spec, "qmul", x, &and(&claims));
    cert.lemmas = lemmas;
    Ok(cert)
}

fn spec(w: u32, p: &str, bias: &str) -> String {
    let rounded = app(
        "bvashr",
        &[&app("bvadd", &[p, bias]), &lit(2 * w, u64::from(w / 2))],
    );
    extract(w - 1, 0, &rounded)
}

fn signed_low(a: &str, b: &str, low: &str) -> String {
    let p = app("bvmul", &[&sext(64, a), &sext(64, b)]);
    eq(&extract(63, 0, &p), low)
}

fn add(a: &str, b: &str) -> String {
    app("bvadd", &[a, b])
}

fn shr(a: &str, k: u64) -> String {
    app("bvlshr", &[a, &lit(32, k)])
}

fn join(hi: &str, lo: &str) -> String {
    app("concat", &[hi, lo])
}

fn lower(a: &str) -> String {
    app("bvand", &[a, &lit(32, 65535)])
}

fn halves(a: &str, b: &str) -> [String; 4] {
    [lower(a), shr(a, 16), lower(b), shr(b, 16)]
}

fn high_column(a: &str, b: &str) -> String {
    let [x, y, u, v] = halves(a, b);
    let mid = add(&mul(32, &y, &u), &shr(&mul(32, &x, &u), 16));
    let carry = shr(&add(&mul(32, &x, &v), &lower(&mid)), 16);
    add(&mul(32, &y, &v), &add(&shr(&mid, 16), &carry))
}

fn wide(a: &str, b: &str) -> String {
    mul(64, &zext(32, a), &zext(32, b))
}

fn high_fact(a: &str, b: &str) -> String {
    eq(&high_column(a, b), &extract(63, 32, &wide(a, b)))
}

/// Split the unsigned product at bit 16. The exact and halves lemmas
/// from the two-word lift plan justify the four partial products and
/// their scaling. Both middle columns fit because each 16x16 product
/// is at most 0xfffe0001 before adding a 16-bit carry.
fn high_lemma() -> Certificate {
    let mut s = Script::new();
    let a = s.declare("a", Sort::Bv(32));
    let b = s.declare("b", Sort::Bv(32));
    let [x, y, u, v] = halves(&a, &b);
    let scale = |t: &str, k| app("bvmul", &[t, &lit(64, 1u64 << k)]);
    let full = |lo: &str, hi: &str| add(&scale(&zext(32, hi), 16), &zext(32, lo));
    let split = app(
        "bvadd",
        &[
            &wide(&x, &u),
            &scale(&add(&wide(&x, &v), &wide(&y, &u)), 16),
            &scale(&wide(&y, &v), 32),
        ],
    );
    s.assert(&eq(&mul(64, &full(&x, &y), &full(&u, &v)), &split));
    for (i, j) in [(&x, &u), (&x, &v), (&y, &u), (&y, &v)] {
        s.assert(&eq(&wide(i, j), &zext(32, &mul(32, i, j))));
    }
    for (i, j) in [(&x, &v), (&y, &u)] {
        s.assert(&app("bvule", &[&mul(32, i, j), &lit(32, 0xfffe_0001)]));
    }
    let claim = high_fact(&a, &b);
    let mut cert = obligation(s, Claim::Spec, "product high word", vec![a, b], &claim);
    let mut t = Script::new();
    let u = t.declare("u", Sort::Bv(16));
    let v = t.declare("v", Sort::Bv(16));
    let prod = app("bvmul", &[&zext(16, &u), &zext(16, &v)]);
    let bound = app("bvule", &[&prod, &lit(32, 0xfffe_0001)]);
    cert.lemmas = lift_two64_mul::lemmas().into_iter().take(2).collect();
    cert.lemmas.push(obligation(
        t,
        Claim::Spec,
        "half-word product bound",
        vec![u, v],
        &bound,
    ));
    cert
}

fn middle(h: &str, a: &str, ah: &str, b: &str, bh: &str) -> String {
    add(h, &add(&mul(32, a, bh), &mul(32, ah, b)))
}

fn words_fact(a: &str, ah: &str, b: &str, bh: &str) -> String {
    let m = middle(&extract(63, 32, &wide(a, b)), a, ah, b, bh);
    eq(
        &join(&m, &mul(32, a, b)),
        &mul(64, &join(ah, a), &join(bh, b)),
    )
}

/// The low 64 bits of a product depend only on the low product and
/// the low words of the two cross products.
fn words_lemma() -> Certificate {
    let mut s = Script::new();
    let [a, ah, b, bh] = ["a", "ah", "b", "bh"].map(|n| s.declare(n, Sort::Bv(32)));
    let scale = |t: &str| app("bvmul", &[t, &lit(64, 1 << 32)]);
    let full = |lo: &str, hi: &str| add(&scale(&zext(32, hi)), &zext(32, lo));
    let split = add(&wide(&a, &b), &scale(&add(&wide(&ah, &b), &wide(&a, &bh))));
    s.assert(&eq(&mul(64, &full(&a, &ah), &full(&b, &bh)), &split));
    for (x, y) in [(&a, &b), (&ah, &b), (&a, &bh)] {
        s.assert(&eq(&extract(31, 0, &wide(x, y)), &mul(32, x, y)));
    }
    let claim = words_fact(&a, &ah, &b, &bh);
    let mut cert = obligation(s, Claim::Spec, "product words", vec![a, ah, b, bh], &claim);
    cert.lemmas = lift_two64_mul::lemmas().into_iter().skip(2).collect();
    cert
}

/// A separate bit-vector identity over an arbitrary double-width
/// product. No premise uses the output of the R-MIR run.
fn rounding_fact(w: u32, p: &str, mid: &str, lo: &str) -> String {
    let words = if w == 32 {
        let shifted = app("bvor", &[&shr(lo, 16), &app("bvshl", &[mid, &lit(32, 16)])]);
        add(&shifted, &app("bvand", &[&shr(lo, 15), &lit(32, 1)]))
    } else {
        let bit = shr(lo, 31);
        let low = add(mid, &bit);
        let carry = app(
            "ite",
            &[&app("bvult", &[&low, &bit]), &lit(32, 1), &lit(32, 0)],
        );
        join(&add(&extract(95, 64, p), &carry), &low)
    };
    let parts = eq(&extract(63, 0, p), &join(mid, lo));
    let rounded = spec(w, p, &lit(2 * w, 1 << (w / 2 - 1)));
    app("=>", &[&parts, &eq(&rounded, &words)])
}

fn rounding_lemma(w: u32) -> Certificate {
    let mut s = Script::new();
    let p = s.declare("p", Sort::Bv(2 * w));
    let mid = s.declare("mid", Sort::Bv(32));
    let lo = s.declare("lo", Sort::Bv(32));
    let claim = rounding_fact(w, &p, &mid, &lo);
    obligation(
        s,
        Claim::Spec,
        "rounded product words",
        vec![p, mid, lo],
        &claim,
    )
}

fn product_fact(a: &str, ah: &str, b: &str, bh: &str) -> String {
    let mid = middle(&high_column(a, b), a, ah, b, bh);
    eq(
        &join(&mid, &mul(32, a, b)),
        &mul(64, &join(ah, a), &join(bh, b)),
    )
}

fn product_lemma() -> Certificate {
    let mut s = Script::new();
    let [a, ah, b, bh] = ["a", "ah", "b", "bh"].map(|n| s.declare(n, Sort::Bv(32)));
    s.assert(&high_fact(&a, &b));
    s.assert(&words_fact(&a, &ah, &b, &bh));
    let claim = product_fact(&a, &ah, &b, &bh);
    let mut cert = obligation(
        s,
        Claim::Spec,
        "signed or unsigned low product",
        vec![a, ah, b, bh],
        &claim,
    );
    cert.lemmas = vec![high_lemma(), words_lemma()];
    cert
}

/// C adds the rounding bit to a packed 64-bit value. R-MIR propagates
/// its carry between words. Prove the bridge with arbitrary words.
fn packed_round(a: &str, b: &str, cross: &str, hi: &str, bit: &str) -> String {
    let lo = add(&add(a, cross), bit);
    let carry = app(
        "ite",
        &[&app("bvult", &[&lo, bit]), &lit(32, 1), &lit(32, 0)],
    );
    let split = join(&add(hi, &carry), &lo);
    let packed = add(&join(hi, &add(b, cross)), &join(&lit(32, 0), bit));
    app("=>", &[&eq(a, b), &eq(&split, &packed)])
}

impl Fixed {
    pub(crate) fn c_lemmas(self) -> Vec<Certificate> {
        let mut lemmas = vec![high_lemma(), words_lemma()];
        if self == Self::Q32 {
            let mut s = Script::new();
            let [a, b, c, h, r] = ["a", "b", "c", "h", "r"].map(|n| s.declare(n, Sort::Bv(32)));
            let fact = packed_round(&a, &b, &c, &h, &r);
            lemmas.push(obligation(
                s,
                Claim::Spec,
                "packed rounding carry",
                vec![a, b, c, h, r],
                &fact,
            ));
        }
        lemmas
    }

    pub(crate) fn c_facts(self, x: &[String]) -> Result<Vec<String>, String> {
        let n = (self.width() / 32) as usize;
        if x.len() != 3 * n {
            return Err("expected a, b, out product inputs".into());
        }
        let (a, b) = (&x[0], &x[n]);
        let mut facts = vec![high_fact(a, b)];
        if self == Self::Q32 {
            let prod = app(
                "bvmul",
                &[&sext(64, &self.pair(x)), &sext(64, &self.pair(&x[n..]))],
            );
            facts.push(packed_round(
                &high_column(a, b),
                &extract(63, 32, &wide(a, b)),
                &add(&mul(32, a, &x[3]), &mul(32, &x[1], b)),
                &extract(95, 64, &prod),
                &shr(&mul(32, a, b), 31),
            ));
        }
        facts.push(words_fact(
            a,
            &self.operand_high(x),
            b,
            &self.operand_high(&x[n..]),
        ));
        Ok(facts)
    }
}
