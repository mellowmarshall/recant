use crate::markup::Doc;
use crate::{palette, panel};
use std::fmt::Write;

pub(super) fn begin_panel(view: &str, height: f64, title: &str, note: &str) -> Doc {
    let mut doc = panel::begin_panel(view, height, title, note);
    let mut css = String::from(
        "text{fill:#666}.bg{fill:white}.title,.ink{fill:#191919}.grid{stroke:#e7e7e7}\
         .axis{stroke:#c2c2c2}.flag{stroke:#dc3c3d}.viz text.flag{fill:#c03232;font-size:14px}\
         @media (prefers-color-scheme:dark){.viz text.flag{fill:#eb6263}}",
    );
    for (i, color) in palette::SERIES_LIGHT.iter().enumerate() {
        write!(
            css,
            ".l{i}{{stroke:{color}}}.m{i}{{fill:{color};stroke:white}}"
        )
        .unwrap();
    }
    doc.text_el("style", &[], &css);
    doc
}
