use super::Tapeout;
use std::fmt::Write;

impl Tapeout {
    #[doc = "IEEE 1481 distributed nets, one extracted channel per spatial link, in ohms and fF."]
    pub fn spef(&self) -> String {
        let mut out = format!(
            r#"*SPEF "IEEE 1481-1998"
*DESIGN "{}"
*DATE "2026-01-01"
*VENDOR "Recant"
*PROGRAM "recant-layout"
*VERSION "2028"
*DESIGN_FLOW "NAME_SCOPE LOCAL"
*DIVIDER /
*DELIMITER :
*BUS_DELIMITER [ ]
*T_UNIT 1 PS
*C_UNIT 1 FF
*R_UNIT 1 OHM
*L_UNIT 1 HENRY
*NAME_MAP
"#,
            self.id
        );
        for (i, n) in self.nets.iter().enumerate() {
            writeln!(out, "*{} {}", i + 1, n.name).unwrap();
        }
        for (i, n) in self.nets.iter().enumerate() {
            let id = i + 1;
            let rc = &n.rc;
            let src = format!("{}:TX_{}", n.source, n.name);
            let dst = format!("{}:RX_{}", n.target, n.name);
            writeln!(
                out,
                "*D_NET *{id} {}\n*CONN\n*I {src} O\n*I {dst} I\n*CAP",
                rc.c_total_ff
            )
            .unwrap();
            let count = rc.pi_segments.len();
            let mut caps = vec![0.; count + 1];
            for s in &rc.pi_segments {
                caps[s.from] += s.half_c_ff;
                caps[s.to] += s.half_c_ff;
            }
            caps[count] += rc.load_cap_ff;
            let mut nodes = vec![src];
            nodes.extend((1..count).map(|j| format!("*{id}:{j}")));
            nodes.push(dst);
            for (j, cap) in caps.iter().enumerate() {
                writeln!(out, "{} {} {cap}", j + 1, nodes[j]).unwrap();
            }
            out.push_str("*RES\n");
            for s in &rc.pi_segments {
                writeln!(
                    out,
                    "{} {} {} {}",
                    s.to, nodes[s.from], nodes[s.to], s.r_ohm
                )
                .unwrap();
            }
            out.push_str("*END\n");
        }
        out
    }
}
