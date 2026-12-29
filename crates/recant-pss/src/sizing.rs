use crate::{Result, circuit::Circuit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Design {
    pub pass: u16,
    pub keeper: u16,
    pub length: u16,
    pub trough: i16,
    pub shifted: bool,
    pub third: i16,
}

pub const BASE: Design = Design {
    pass: 500,
    keeper: 280,
    length: 1000,
    trough: 0,
    shifted: false,
    third: 0,
};

fn resize(model: &str, width: u16, length: u16) -> Result<String> {
    let mut words = model.split_whitespace();
    let mut result = words.next().ok_or("missing model")?.to_owned();
    let old = model
        .split_whitespace()
        .find_map(|w| w.strip_prefix("w="))
        .and_then(|w| w.strip_suffix('u'))
        .and_then(|w| w.parse::<f64>().ok())
        .ok_or("expected width in um")?;
    let w = f64::from(width) / 1000.;
    for word in words {
        let (k, value) = word.split_once('=').ok_or("bad MOS parameter")?;
        let x: f64 = value
            .strip_suffix(['u', 'p'])
            .ok_or("expected u or p unit")?
            .parse()
            .map_err(|_| "invalid dimension")?;
        let (v, unit) = match k {
            "w" => (w, 'u'),
            "l" => (f64::from(length) / 1000., 'u'),
            "ad" | "as" => (x * w / old, 'p'),
            "pd" | "ps" => (x + 2. * (w - old), 'u'),
            _ => return Err("unknown MOS parameter".into()),
        };
        let v = (v * 1e9).round() / 1e9;
        result.push_str(&format!(" {k}={v}{unit}"));
    }
    Ok(result)
}

impl Design {
    pub fn circuit(self, original: &Circuit) -> Result<Circuit> {
        let mut c = original.clone();
        c.shape(
            f64::from(self.trough) / 1000.,
            f64::from(self.third) / 1000.,
            self.shifted,
        )?;
        let mut models = Vec::new();
        for m in &mut c.mos {
            let model = &original.models[m.model];
            let mut sized = model.clone();
            if m.weak {
                sized = resize(model, 280, self.length)?;
            } else if m.body != 1 && m.nodes[0] != 2 {
                if model.contains(" w=0.5u ") {
                    sized = resize(model, self.pass, 280)?;
                } else if model.contains(" w=0.28u ") {
                    sized = resize(model, self.keeper, 280)?;
                }
            }
            m.model = models.iter().position(|s| s == &sized).unwrap_or_else(|| {
                models.push(sized);
                models.len() - 1
            });
        }
        c.models = models;
        Ok(c)
    }

    pub fn json(self) -> String {
        format!(
            r#"{{"pass_nm":{},"keeper_nm":{},"clamp_length_nm":{},"trough_mv":{},"shifted":{},"clamp_mv":{},"a3_a1":{}}}"#,
            self.pass,
            self.keeper,
            self.length,
            self.trough,
            self.shifted,
            if self.shifted { self.trough } else { 0 },
            f64::from(self.third) / 1000.
        )
    }

    pub fn coordinates(self) -> [i16; 6] {
        [
            self.pass as i16,
            self.keeper as i16,
            self.length as i16,
            self.trough,
            self.shifted as i16,
            self.third,
        ]
    }
}

pub fn domain(weak: bool) -> Vec<Design> {
    let mut choices = Vec::new();
    for pass in [500, 400, 700, 280] {
        for keeper in [280, 350, 420] {
            for &length in if weak {
                &[1000, 600, 1500][..]
            } else {
                &[1000][..]
            } {
                for trough in [0, -10, -20, -40, -60, -100, -150, -200, -250] {
                    for shifted in [false, true] {
                        if shifted && trough == 0 {
                            continue;
                        }
                        for third in [
                            0, -20, 20, -50, 50, -80, 80, -125, 125, -180, 180, -250, 250,
                        ] {
                            choices.push(Design {
                                pass,
                                keeper,
                                length,
                                trough,
                                shifted,
                                third,
                            });
                        }
                    }
                }
            }
        }
    }
    choices
}
