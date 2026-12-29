use super::*;
use crate::energy::{Meter, closes};
use std::{fs, path::Path, process::Command};

fn resonator(t: &Trace, a: f64, b: f64, omitted: &str) -> Energy {
    let mut m = Meter::new(Window::new(t, a, b).unwrap());
    m.source("bat", "s", "0", "battery").unwrap();
    m.r("s", "p", 1e4, "source").unwrap();
    m.l("t", 196.0942098469572e-6, "coil_field").unwrap();
    if omitted != "copper" {
        m.r("z", "0", 1.3834021811458608, "coil_copper").unwrap();
    }
    if omitted != "core" {
        m.r("p", "0", 437433.9900759827, "coil_core").unwrap();
    }
    m.c("p", "0", 7.707828042408e-12, "coil_field").unwrap();
    m.c("p", "0", 120e-12, "load").unwrap();
    m.finish().unwrap()
}

fn measured_pair(hidden: bool) -> Trace {
    let samples = if hidden {
        [
            [
                1.5822510286141594e-5,
                -0.8081992266603336,
                -0.7360907383009545,
                -0.000498573939190046,
                -0.0003603969590224885,
                7.210848835937907e-6,
            ],
            [
                1.5827510286141595e-5,
                -0.7953618474573005,
                -0.721808290936198,
                -0.0005242688041178277,
                -0.00037897063577244046,
                7.355355652110247e-6,
            ],
        ]
    } else {
        [
            [
                1.5822505854707483e-5,
                -0.80821025231168,
                -0.7427565643800549,
                -0.0005039657831101286,
                -0.0003642944835410754,
                6.5453687931625116e-6,
            ],
            [
                1.5827505854707483e-5,
                -0.7953735745128265,
                -0.7283204329691342,
                -0.000529892873028205,
                -0.00038303602542342314,
                6.705314154369224e-6,
            ],
        ]
    };
    Trace::new(
        ["time", "s", "p", "z", "i(lt)", "i(vbat)"]
            .iter()
            .enumerate()
            .map(|(i, name)| (name.to_string(), vec![samples[0][i], samples[1][i]]))
            .collect(),
    )
    .unwrap()
}

#[test]
fn copper_and_core_must_both_be_counted() {
    let t = measured_pair(false);
    for loss in ["none", "copper", "core"] {
        let e = resonator(&t, t.t[0], t.end(), loss);
        assert_eq!(e.closed(), loss == "none");
        assert_eq!(e.dissipated, e.loss + e.ports);
    }
}

#[test]
fn unmetered_load_fails_in_ngspice() {
    let tools = Path::new(include_str!("../../../../config/tools-dir").trim());
    let binary = tools.join("bin/ngspice");
    for hidden in [false, true] {
        let pair = measured_pair(hidden);
        assert_eq!(
            resonator(&pair, pair.t[0], pair.end(), "").closed(),
            !hidden
        );
        if binary.is_file() {
            let dir = std::env::temp_dir().join(format!("vlab-{}-tank", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let extra = if hidden { "Rhidden p 0 1e6" } else { "" };
            let deck = format!(
                "Resonator energy check
Vbat s 0 SIN(0 0.9 1e6)
Rsrc s p 10k
Lt p z 196.0942098469572u
Rt z 0 1.3834021811458608
Rcore p 0 437433.9900759827
Ct p 0 7.707828042408p
Cload p 0 120p
.option method=trap reltol=1e-5 abstol=1e-12
{extra}
.save v(s) v(p) v(z) i(lt) i(vbat)
.tran 5n 30u 0 5n
.end\n"
            );
            fs::write(dir.join("tank.cir"), deck).unwrap();
            let result = Command::new(&binary)
                .current_dir(&dir)
                .args(["-n", "-b", "-r", "tank.raw", "tank.cir"])
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            let t = Trace::load(dir.join("tank.raw")).unwrap();
            fs::remove_file(dir.join("tank.cir")).unwrap();
            fs::remove_file(dir.join("tank.raw")).unwrap();
            fs::remove_dir(&dir).unwrap();
            for omit in ["", "copper", "core"] {
                assert!((t.end() - 3e-5).abs() < 1e-16);
                let e = resonator(&t, 1e-5, t.end(), omit);
                assert_eq!(e.closed(), !hidden && omit.is_empty(), "{}", e.residual_pct);
            }
        }
    }
}

#[test]
fn large_io_supply_cannot_mask_battery_error() {
    let t = Trace::new(HashMap::from([
        ("time".into(), vec![0., 1.]),
        ("v".into(), vec![1.; 2]),
        ("i(vbat)".into(), vec![-1.; 2]),
        ("i(vio)".into(), vec![-73.; 2]),
        ("i(vload)".into(), vec![73.99; 2]),
    ]))
    .unwrap();
    let mut m = Meter::new(Window::new(&t, 0., 1.).unwrap());
    m.source("bat", "v", "0", "battery").unwrap();
    m.source("io", "v", "0", "io_supply").unwrap();
    m.port("load", "v", "core").unwrap();
    let e = m.finish().unwrap();
    assert!(e.residual_pct < 0.1 && (e.residual_bat_pct - 1.).abs() < 1e-9);
    assert!(!e.closed());
    assert!(closes(0.1, 0.1));
    for bad in [-0.01, 0.100001, f64::INFINITY, f64::NAN] {
        assert!(!closes(bad, 0.) && !closes(0., bad));
    }
}

#[test]
fn one_failed_gate_fails_the_run() {
    let mut settings = case();
    settings["endurance_required"] = false.into();
    settings["stimulus"] = "active".into();
    let c = serde_json::from_value(settings).unwrap();
    for ok in [false, true] {
        let mut out = json!({"verdicts":{"logic":true,"energy":ok}});
        crate::endurance::judge(&mut out, &c, &Logic::default());
        assert_eq!(out["passed"], ok);
    }
}

fn ports(components: &[(&str, f64)], measure: fn(&mut Meter) -> Result<()>) -> Value {
    let mut data = HashMap::from([
        ("time".into(), vec![0., 1.]),
        ("i(vbat)".into(), vec![0.; 2]),
    ]);
    for &(key, value) in components {
        data.insert(key.into(), vec![value; 2]);
    }
    let trace = Trace::new(data).unwrap();
    let mut meter = Meter::new(Window::new(&trace, 0., 1.).unwrap());
    meter.source("bat", "0", "0", "battery").unwrap();
    measure(&mut meter).unwrap();
    json!(meter.finish().unwrap())
}

#[test]
fn aggressor_gate_has_a_separate_meter() {
    let book = ports(
        &[("agg", 3.), ("i(vagg)", -2.), ("i(vaggi)", 2.)],
        package::aggressor,
    );
    assert_eq!(book["ports"]["aggressor_gate"], 6.);
    assert_eq!(book["source"]["aggressor_gate"], 6.);
    assert_eq!(book["residual_pct"], 0.);
}

#[test]
fn clamp_and_domain_meters_use_the_same_rail() {
    let book = ports(
        &[
            ("d_vio", 3.),
            ("d_vcore", 2.),
            ("d_vpil", 1.),
            ("i(vioa)", 1.),
            ("i(vcl_io)", 2.),
            ("i(vcl_core)", 3.),
            ("i(vcl_pil)", 4.),
        ],
        package::supply_ports,
    );
    assert_eq!(book["ports"]["io_domain"], 3.);
    assert_eq!(book["ports"]["rail_clamp"], 16.);
    assert_eq!(book["ports_J"], 19.);
}
