use crate::Result;
use std::{fs, io::Read, path::Path};

struct Axis {
    base: usize,
    w: [f64; 4],
    dw: [f64; 4],
}

pub struct Table {
    n: usize,
    start: f64,
    scale: f64,
    floor: f64,
    sign: f64,
    samples: Vec<[f64; 4]>,
    junction: Vec<[f64; 2]>,
}

#[derive(Default)]
pub struct Point {
    pub f: [f64; 4],
    pub jac: [[f64; 4]; 3],
    pub body: [f64; 2],
    pub slope: [f64; 2],
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| {
        let mut v = i as u32;
        for _ in 0..8 {
            v = (v >> 1) ^ ((v & 1).wrapping_neg() & 0xedb88320);
        }
        v
    });
    !data
        .iter()
        .fold(!0u32, |c, &x| table[((c as u8) ^ x) as usize] ^ (c >> 8))
}

fn take<const N: usize>(buf: &mut &[u8]) -> Result<[u8; N]> {
    let mut data = [0; N];
    buf.read_exact(&mut data).map_err(|_| "truncated LUT")?;
    Ok(data)
}

fn number(buf: &mut &[u8]) -> Result<f64> {
    let x = f64::from_le_bytes(take(buf)?);
    if x.is_finite() {
        Ok(x)
    } else {
        Err("nonfinite LUT".into())
    }
}

pub fn load(
    path: &Path,
    models: &[String],
    intervals: usize,
    extended: bool,
    corner: &str,
) -> Result<Vec<Table>> {
    decode(
        &fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
        models,
        intervals,
        extended,
        corner,
    )
}

fn decode(
    bytes: &[u8],
    models: &[String],
    intervals: usize,
    extended: bool,
    corner: &str,
) -> Result<Vec<Table>> {
    let (mut buf, tail) = bytes.split_last_chunk::<4>().ok_or("empty LUT")?;
    if crc32(buf) != u32::from_le_bytes(*tail)
        || take::<8>(&mut buf)? != format!("RPSS{corner}03").as_bytes()
    {
        return Err("bad LUT signature or checksum".into());
    }
    let n = u32::from_le_bytes(take(&mut buf)?) as usize;
    let count = u32::from_le_bytes(take(&mut buf)?) as usize;
    let start = number(&mut buf)?;
    let step = number(&mut buf)?;
    let floor = number(&mut buf)?;
    let mut tables = Vec::new();
    let asap = models.first().is_some_and(|m| m.contains("lvt"));
    let limit: f64 = if asap {
        0.08
    } else if extended {
        0.45
    } else {
        0.25
    };
    let span = if asap { 0.8 } else { 2. };
    let margin = (limit / (span / intervals as f64)).ceil() as usize + 1;
    if !(12..=80).contains(&intervals)
        || count == 0
        || count != models.len()
        || floor != limit
        || n != intervals + 2 * margin + 1
        || step != span / intervals as f64
        || start != -(margin as f64) * step
    {
        return Err("invalid voltage grid or model count".into());
    }
    for model in models {
        let len = u32::from_le_bytes(take(&mut buf)?) as usize;
        if buf.get(..len) != Some(model.as_bytes()) || (model.contains("lvt") != (floor == 0.08)) {
            return Err(format!("wrong LUT geometry for {model}"));
        }
        buf = &buf[len..];
        let dc = number(&mut buf)?;
        let mut samples = Vec::with_capacity(n * n * n);
        for _ in 0..n * n * n {
            samples.push([
                number(&mut buf)?,
                number(&mut buf)?,
                number(&mut buf)?,
                number(&mut buf)?,
            ]);
        }
        let mut junction = Vec::with_capacity(n);
        for i in 0..n {
            let currents = [number(&mut buf)?, number(&mut buf)?];
            if currents
                .iter()
                .any(|&j| (i < margin && j > 0.) || (i > margin && j < 0.))
            {
                return Err(format!(
                    "invalid junction current sign for {model} at index {i}"
                ));
            }
            junction.push(currents);
        }
        let table = Table {
            n,
            start,
            scale: step.recip(),
            floor,
            sign: if model.starts_with('p') { -1. } else { 1. },
            samples,
            junction,
        };
        table.validate_dc(margin, margin + intervals, dc)?;
        tables.push(table);
    }
    if !buf.is_empty() {
        return Err("trailing LUT data".into());
    }
    Ok(tables)
}

impl Table {
    fn validate_dc(&self, lo: usize, hi: usize, measured: f64) -> Result<()> {
        let row = (lo * self.n + hi) * self.n;
        let off = self.samples[row + lo];
        let on = self.samples[row + hi];
        let id = on[0].exp() * (hi - lo) as f64 / self.scale;
        let drain = on[2] - off[2];
        let source = on[3] - off[3];
        if !(measured > 0.
            && (id / measured - 1.).abs() < 1e-8
            && drain > source.abs()
            && on[1] < off[1])
        {
            return Err("inconsistent BSIM drain current or charge partition".into());
        }
        Ok(())
    }

    #[inline]
    fn axis(&self, v: f64) -> Result<Axis> {
        let x = (v - self.start) * self.scale;
        if !(v >= -self.floor
            && v <= if self.floor == 0.08 {
                0.88
            } else {
                2. + self.floor
            })
        {
            return Err(format!(
                "body-relative bias {v} V outside LUT, lower limit -{} V",
                self.floor
            ));
        }
        let base = (x as usize).max(1).min(self.n - 3) - 1;
        let u = x - (base + 1) as f64;
        let t = 1. - u;
        Ok(Axis {
            base,
            w: [
                -0.5 * u * t * t,
                1. - u * u * (2.5 - 1.5 * u),
                0.5 * u * (1. + u * (4. - 3. * u)),
                -0.5 * u * u * t,
            ],
            dw: [
                t * (1.5 * u - 0.5),
                u * (4.5 * u - 5.),
                0.5 + u * (4. - 4.5 * u),
                u * (1.5 * u - 1.),
            ]
            .map(|v| v * self.scale),
        })
    }

    pub fn eval(&self, [vg, vd, vs]: [f64; 3]) -> Result<Point> {
        let g = self.axis(self.sign * vg)?;
        let d = self.axis(self.sign * vd)?;
        let s = self.axis(self.sign * vs)?;
        let mut out = Point::default();
        for (j, a) in [&d, &s].into_iter().enumerate() {
            for k in 0..4 {
                let val = self.junction[a.base + k][j];
                out.body[j] += self.sign * a.w[k] * val;
                out.slope[j] += a.dw[k] * val;
            }
        }
        for z in 0..4 {
            let mut plane = [0.; 4];
            let mut dg = [0.; 4];
            let mut dd = [0.; 4];
            for y in 0..4 {
                let offset = ((s.base + z) * self.n + g.base + y) * self.n + d.base;
                let p = &self.samples[offset..offset + 4];
                for k in 0..4 {
                    let dot = |w: [f64; 4]| {
                        w[0] * p[0][k] + w[1] * p[1][k] + w[2] * p[2][k] + w[3] * p[3][k]
                    };
                    let value = dot(d.w);
                    plane[k] += g.w[y] * value;
                    dg[k] += g.dw[y] * value;
                    dd[k] += g.w[y] * dot(d.dw);
                }
            }
            for k in 0..4 {
                out.f[k] += s.w[z] * plane[k];
                out.jac[0][k] += s.w[z] * dg[k];
                out.jac[1][k] += s.w[z] * dd[k];
                out.jac[2][k] += s.dw[z] * plane[k];
            }
        }
        let conductance = out.f[0].exp();
        out.f[0] = conductance * (vd - vs);
        for j in 0..3 {
            out.f[j + 1] *= self.sign;
            out.jac[j][0] *= self.sign * out.f[0];
        }
        out.jac[1][0] += conductance;
        out.jac[2][0] -= conductance;
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
