use super::{SignoffAtlasError as Error, bundle::coordinate};
use crate::markup::{Doc, Px};
use crate::palette;
use crate::panel::{WIDTH, begin_panel, short, text, trim_label};
use std::fmt::{Display, Write};

pub(super) struct Panel {
    pub doc: Doc,
    height: f64,
}

impl Panel {
    pub fn new(view: &str, height: f64, title: &str, note: &str) -> Result<Self, Error> {
        coordinate(height, f64::MAX)?;
        let mut doc = begin_panel(view, height, title, note);
        let mut css = String::from(concat!(
            ".viz .bg{fill:#fff}.viz text{fill:#545b68}",
            ".viz .title,.viz .ink,.viz .field{fill:#191919}",
            ".viz text.flag{font:700 14px monospace;letter-spacing:0;fill:#c03232}",
            ".viz rect.flag,.viz .cutoff{stroke:#c03232;stroke-width:2}",
            ".viz .field{font:12px monospace}.viz .heading{font-weight:650}",
            ".viz .track{fill:#e7e7e7}.viz .grid{stroke:#e7e7e7}"
        ));
        for slot in [0, 1, 6] {
            write!(
                css,
                ".viz .m{slot}{{fill:{};stroke:none}}",
                palette::SERIES_LIGHT[slot]
            )
            .unwrap();
        }
        css.push_str(concat!(
            "@media(prefers-color-scheme:dark){.viz .bg{fill:#191919}",
            ".viz text{fill:#b5bdcb}.viz .title,.viz .ink,.viz .field{fill:#efefef}",
            ".viz text.flag{fill:#eb6263}.viz rect.flag,.viz .cutoff{stroke:#eb6263}",
            ".viz .track{fill:#303030}.viz .grid{stroke:#303030}}"
        ));
        doc.text_el("style", &[], &css);
        Ok(Self { doc, height })
    }

    pub fn headings(&mut self, y: f64, fields: &[(f64, &str)]) {
        for &(x, name) in fields {
            text(&mut self.doc, x, y, "heading", name);
        }
    }

    pub fn divider(&mut self, y: f64) {
        self.doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("x1", &28),
                ("x2", &996),
                ("y1", &Px(y)),
                ("y2", &Px(y)),
            ],
        );
    }

    pub fn row(&mut self, domain: &str, index: usize, name: &str) {
        self.doc.open(
            "g",
            &[
                ("data-row", &domain),
                ("data-index", &index),
                ("data-name", &name),
            ],
        );
        self.doc.text_el("title", &[], name);
    }

    pub fn label(&mut self, x: f64, y: f64, key: &str, label: &str, columns: usize) {
        self.field(x, y, key, &label, &trim_label(label, columns));
    }

    pub fn field(&mut self, x: f64, y: f64, key: &str, value: &dyn Display, shown: &str) {
        self.doc.text_el(
            "text",
            &[
                ("class", &"field"),
                ("x", &Px(x)),
                ("y", &Px(y)),
                ("data-series", &key),
                ("data-source", value),
            ],
            shown,
        );
    }

    pub fn metric(&mut self, x: f64, y: f64, key: &str, value: f64) {
        self.field(x, y, key, &value, &short(value));
    }

    pub fn bar(&mut self, x: f64, y: f64, width: f64, class: &str, key: &str) -> Result<(), Error> {
        let left = coordinate(x, WIDTH)?;
        let top = coordinate(y - 9.0, self.height - 10.0)?;
        let w = coordinate(width, WIDTH - x)?;
        self.doc.leaf(
            "rect",
            &[
                ("x", &left),
                ("y", &top),
                ("width", &w),
                ("height", &10),
                ("class", &class),
                ("data-bar", &key),
            ],
        );
        Ok(())
    }

    pub fn marker(&mut self, x: f64, y: f64, key: &str, value: f64) -> Result<(), Error> {
        let x = coordinate(x, WIDTH)?;
        let a = coordinate(y - 13.0, self.height)?;
        let b = coordinate(y + 5.0, self.height)?;
        self.doc.leaf(
            "line",
            &[
                ("class", &"cutoff"),
                ("x1", &x),
                ("x2", &x),
                ("y1", &a),
                ("y2", &b),
                ("data-series", &key),
                ("data-source", &value),
            ],
        );
        Ok(())
    }
}
