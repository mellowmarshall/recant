use super::{Invalid, Point, Result, Tapeout, require};
use std::str::SplitWhitespace;

struct Def<'a>(SplitWhitespace<'a>);

impl Def<'_> {
    fn token(&mut self, expected: &str) -> Result<()> {
        if self.0.next() != Some(expected) {
            return Err(Invalid(format!("expected DEF token {expected}")));
        }
        Ok(())
    }

    fn syntax(&mut self, words: &str) -> Result<()> {
        for word in words.split_ascii_whitespace() {
            self.token(word)?;
        }
        Ok(())
    }

    fn number(&mut self) -> Result<i32> {
        self.0
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|&n| n >= 0)
            .ok_or_else(|| Invalid("bad DEF number".into()))
    }

    fn point(&mut self, p: Point) -> Result<()> {
        self.token("(")?;
        require(
            (self.number()?, self.number()?) == p,
            "wrong DEF placement or route",
        )?;
        self.token(")")
    }

    fn section(&mut self, name: &str, count: usize) -> Result<()> {
        self.token(name)?;
        require(self.number()? as usize == count, "wrong DEF section size")?;
        self.token(";")
    }
}

impl Tapeout {
    #[doc = "Parse the emitted DEF subset and cross-check counts, placement, connections and all route points."]
    pub fn verify_def(&self, def: &str) -> Result<()> {
        let mut d = Def(def.split_whitespace());
        d.syntax(r#"VERSION 5.8 ; DIVIDERCHAR "/" ; BUSBITCHARS "[]" ; DESIGN"#)?;
        d.token(&self.id)?;
        d.syntax("; UNITS DISTANCE MICRONS")?;
        require(
            f64::from(d.number()?) * self.grid.rules.dbu.um() == 1.0,
            "wrong DEF units",
        )?;
        d.syntax("; DIEAREA")?;
        d.point((0, 0))?;
        d.point(self.grid.size)?;
        d.token(";")?;
        d.section("COMPONENTS", self.cells.len())?;
        for c in &self.cells {
            d.token("-")?;
            d.token(&c.layout.name)?;
            d.token(&c.layout.name)?;
            d.syntax("+ FIXED")?;
            d.point(c.origin)?;
            d.syntax("N ;")?;
        }
        d.syntax("END COMPONENTS")?;
        d.section("PINS", self.clocks().count())?;
        for (_, c) in self.clocks() {
            d.token("-")?;
            d.token(&c.name)?;
            d.syntax("+ NET")?;
            d.token(&c.name)?;
            d.syntax("+ SPECIAL + DIRECTION INPUT + USE CLOCK + LAYER")?;
            d.token(&c.root_mask.def())?;
            d.point((0, 0))?;
            d.point((2, 2))?;
            d.syntax("+ FIXED")?;
            d.point(c.root)?;
            d.syntax("N ;")?;
        }
        d.syntax("END PINS")?;
        d.section("BLOCKAGES", self.keepouts().count())?;
        for (mask, (lo, hi)) in self.keepouts() {
            d.syntax("- LAYER")?;
            d.token(&mask.def())?;
            d.token("RECT")?;
            d.point(lo)?;
            d.point(hi)?;
            d.token(";")?;
        }
        d.syntax("END BLOCKAGES")?;
        d.section("SPECIALNETS", self.clocks().count())?;
        for (instance, c) in self.clocks() {
            d.token("-")?;
            d.token(&c.name)?;
            d.syntax("( PIN")?;
            d.token(&c.name)?;
            d.syntax(") (")?;
            d.token(instance)?;
            d.token(&c.pin)?;
            d.syntax(") + USE CLOCK")?;
            for (layer, (lo, hi)) in &c.metal {
                d.syntax("+ RECT")?;
                d.token(&layer.def())?;
                d.point(*lo)?;
                d.point(*hi)?;
            }
            d.token(";")?;
        }
        d.syntax("END SPECIALNETS")?;
        d.section("NETS", self.nets.len())?;
        for n in &self.nets {
            d.token("-")?;
            d.token(&n.name)?;
            for (instance, dir) in [(&n.source, "TX"), (&n.target, "RX")] {
                d.token("(")?;
                d.token(instance)?;
                d.token(&format!("{dir}_{}", n.name))?;
                d.token(")")?;
            }
            d.syntax("+ ROUTED")?;
            let mut routes = 0;
            for t in &n.route.traces {
                if routes > 0 {
                    d.token("NEW")?;
                }
                d.token(&t.mask.def())?;
                for &p in &t.points {
                    d.point(p)?;
                }
                routes += 1;
            }
            for &(m, (a, b)) in &n.route.cuts {
                let tier = m.layer.1;
                if m.name == "CU" || (m.name == "TSV" && tier == 1) {
                    continue;
                }
                if routes > 0 {
                    d.token("NEW")?;
                }
                let hybrid = m.name == "TSV";
                d.token(&format!("T{tier}_{}", if hybrid { "RDL" } else { "M5" }))?;
                d.point((a.0.midpoint(b.0), a.1.midpoint(b.1)))?;
                if hybrid {
                    d.token("HYBRID")?;
                } else {
                    d.token(&format!("T{tier}_V5"))?;
                }
                routes += 1;
            }
            require(routes > 0, "unrouted DEF net")?;
            d.token(";")?;
        }
        d.syntax("END NETS END DESIGN")?;
        require(d.0.next().is_none(), "trailing DEF data")
    }
}
