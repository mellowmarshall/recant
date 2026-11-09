//! The figures issue #419's texts quote, read back from the committed
//! `lal2_front.tsv` (`recant_energy::FRONT_TSV`) against #410's counts at
//! the #20 slice's logic-stage price (`lal2_datapath.tsv`), as
//! `recant_spice::lal2_front_md` computes them: a changed table or a
//! changed rule fails here before a text goes stale.

use recant_energy::measured::{Row, Table};

fn front() -> Table {
    Table::parse(recant_energy::FRONT_TSV, "unit").unwrap()
}

/// The point columns of a row.
const AT: [&str; 6] = ["clock_hz", "flavor", "vdd_v", "wire", "corner", "temp_c"];

fn key(r: &Row) -> Vec<String> {
    AT.iter().map(|c| r.cell(c).unwrap().to_string()).collect()
}

/// The SE's delivered energy at a row's point.
fn se_dlv(r: &Row) -> f64 {
    let t = Table::parse(recant_energy::DATAPATH_TSV, "unit").unwrap();
    let k = key(r);
    let mut want: Vec<(&str, &str)> = vec![("unit", "prefix")];
    want.extend(AT.iter().zip(&k).map(|(c, v)| (*c, v.as_str())));
    let p = t.one(&want).unwrap();
    let (s, c) = (p.num("stages").unwrap(), p.num("copy_stages").unwrap());
    p.num("clocks_delivered_j").unwrap() * (s + c) / (s * s)
}

/// `unit`'s rows.
fn rows<'a>(t: &'a Table, unit: &str) -> Vec<Row<'a>> {
    t.select(&[("unit", unit)]).unwrap()
}

/// The same point's row of `unit`.
fn at<'a>(t: &'a Table, unit: &str, r: &Row) -> Row<'a> {
    let k = key(r);
    let mut want: Vec<(&str, &str)> = vec![("unit", unit)];
    want.extend(AT.iter().zip(&k).map(|(c, v)| (*c, v.as_str())));
    t.one(&want).unwrap()
}

/// The stage-2 picks (10 and 1 MHz) at TT 25 °C, both wires.
fn stage2(r: &Row) -> bool {
    r.cell("clock_hz").unwrap() != "100000000" && r.cell("corner").unwrap() == "TT"
}

fn dlv(r: &Row) -> f64 {
    r.num("clocks_delivered_j").unwrap()
}

/// The ring stages' delivered hold at `p` ports over one port's, and its
/// extra as a % of #410's upper side's (1 + 0.25·(p − 1)), every point.
fn ring(t: &Table, p: usize) -> Vec<String> {
    rows(t, &format!("rf_hold_p{p}_ring"))
        .iter()
        .map(|r| {
            let one = at(t, "rf_hold_p1_ring", r);
            let x = dlv(r) / dlv(&one);
            let up = 1.0 + 0.25 * (p as f64 - 1.0);
            let k = key(r);
            format!(
                "{} {} {} {}: {x:.3}, {:.1}%",
                k[0],
                k[3],
                k[4],
                k[5],
                (x - 1.0) / (up - 1.0) * 100.0
            )
        })
        .collect()
}

#[test]
fn the_read_gates_hold_effect() {
    let t = front();
    let (five, ten) = (ring(&t, 5), ring(&t, 10));
    eprintln!("{five:#?}\n{ten:#?}");
    assert_eq!(five, RING_5);
    assert_eq!(ten, RING_10);
}

fn functional(r: &Row) -> bool {
    r.cell("functional").unwrap() == "yes"
}

/// One block's delivered ratio to its count over the functional
/// stage-2 points (TT 25 °C, 10 and 1 MHz, both wires).
fn ratios(t: &Table, unit: &str, f: &dyn Fn(&Table, &Row) -> f64) -> Vec<f64> {
    rows(t, unit)
        .iter()
        .filter(|r| stage2(r) && functional(r) && r.cell("negative").unwrap() == "no")
        .map(|r| f(t, r))
        .collect()
}

/// Each quoted point's figure, not just the range's ends.
fn each(v: &[f64]) -> String {
    let x: Vec<String> = v.iter().map(|x| format!("{x:.3}")).collect();
    x.join(" ")
}

#[test]
fn the_blocks_against_410s_counts() {
    let t = front();
    let mut lines = Vec::new();
    for x in ["", "_a31"] {
        let segments = if x.is_empty() { 1.0 } else { 5.0 };
        let ts = ratios(&t, &format!("ts_row_sel{x}"), &|t, s| {
            (dlv(s) + 154.0 * dlv(&at(t, &format!("ts_row_unsel{x}"), s))) / (155.0 * se_dlv(s))
        });
        lines.push(format!("thread select{x} / 155 SE: {}", each(&ts)));
        let idle = ratios(&t, &format!("bl_column_idle{x}"), &|_, r| {
            34.0 * segments * dlv(r) / se_dlv(r)
        });
        lines.push(format!(
            "unselected rows' clock load{x}, SE per port: {}",
            each(&idle)
        ));
        let read = ratios(&t, &format!("bl_read{x}"), &|_, r| dlv(r) / se_dlv(r));
        lines.push(format!("read{x} / 34 SE: {}", each(&read)));
    }
    for (u, n) in [("dec5_31", 51.0), ("eq5", 9.0)] {
        let v = ratios(&t, u, &|_, r| dlv(r) / (n * se_dlv(r)));
        lines.push(format!("{u} / {n} SE: {}", each(&v)));
    }
    eprintln!("{lines:#?}");
    assert_eq!(lines, BLOCKS);
}

/// No figure is read from a point that is not functional, and the ones
/// that are not are those the texts name.
#[test]
fn the_points_that_are_not_functional() {
    let t = front();
    let mut no: Vec<String> = Vec::new();
    for r in rows(&t, "bl_column_idle")
        .iter()
        .chain(rows(&t, "bl_column_idle_a31").iter())
    {
        if !functional(r) {
            no.push(format!(
                "{} {} {} {}",
                r.cell("unit").unwrap(),
                r.cell("clock_hz").unwrap(),
                r.cell("corner").unwrap(),
                r.cell("temp_c").unwrap()
            ));
        }
    }
    eprintln!("{no:#?}");
    assert_eq!(no, NOT_FUNCTIONAL);
}

const NOT_FUNCTIONAL: [&str; 5] = [
    "bl_column_idle 10000000 TT 25",
    "bl_column_idle 10000000 SS -40",
    "bl_column_idle 10000000 SS 125",
    "bl_column_idle 1000000 SS -40",
    "bl_column_idle_a31 100000000 TT 25",
];

const RING_5: [&str; 9] = [
    "10000000 median TT 25: 1.042, 4.2%",
    "10000000 median SS -40: 1.039, 3.9%",
    "10000000 median SS 125: 1.037, 3.7%",
    "1000000 median TT 25: 1.038, 3.8%",
    "1000000 median SS -40: 1.036, 3.6%",
    "1000000 median SS 125: 1.020, 2.0%",
    "100000000 median TT 25: 1.050, 5.0%",
    "100000000 median SS -40: 1.047, 4.7%",
    "100000000 median SS 125: 1.039, 3.9%",
];
const RING_10: [&str; 9] = [
    "10000000 median TT 25: 1.095, 4.2%",
    "10000000 median SS -40: 1.089, 4.0%",
    "10000000 median SS 125: 1.084, 3.7%",
    "1000000 median TT 25: 1.087, 3.8%",
    "1000000 median SS -40: 1.082, 3.6%",
    "1000000 median SS 125: 1.046, 2.0%",
    "100000000 median TT 25: 1.114, 5.0%",
    "100000000 median SS -40: 1.108, 4.8%",
    "100000000 median SS 125: 1.089, 3.9%",
];
const BLOCKS: [&str; 8] = [
    "thread select / 155 SE: 1.832",
    "unselected rows' clock load, SE per port: 491.375",
    "read / 34 SE: 4.490",
    "thread select_a31 / 155 SE: 1.933 1.833",
    "unselected rows' clock load_a31, SE per port: 480.466 499.854",
    "read_a31 / 34 SE: 0.877 0.955",
    "dec5_31 / 51 SE: 0.801 0.835 0.782 0.821",
    "eq5 / 9 SE: 0.856 0.914 0.854 0.912",
];

/// The rows with an energy below 0, which no ledger may read as a price.
#[test]
fn the_negative_rows() {
    let t = front();
    let units = [
        "bl_read",
        "bl_read_a31",
        "bl_column_idle",
        "bl_column_idle_a31",
        "ts_row_sel",
        "ts_row_unsel",
    ];
    let mut neg = Vec::new();
    for u in units {
        for r in rows(&t, u)
            .iter()
            .filter(|r| r.cell("negative").unwrap() == "yes")
        {
            neg.push(format!(
                "{u} {} {} {}",
                r.cell("clock_hz").unwrap(),
                r.cell("corner").unwrap(),
                r.cell("temp_c").unwrap()
            ));
        }
    }
    let all: usize = t.select(&[("negative", "yes")]).unwrap().len();
    assert_eq!((neg, all), (vec!["bl_read 1000000 SS 125".to_string()], 1));
}
