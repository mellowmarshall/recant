use super::suite::Row;
use recant_smt::{cert::Outcome, model::Val, sha256, solver};
use std::fmt::Write;

fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\x1f' => write!(out, "\\u{:04x}", u32::from(c)).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn cell(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            c if c.is_control() => out.push(' '),
            '&' | '<' | '>' | '|' | '\\' | '`' | '_' | '*' | '[' | ']' | '~' => {
                write!(out, "&#{};", u32::from(c)).unwrap()
            }
            _ => out.push(c),
        }
    }
    out
}

pub fn render(rows: &[Row]) -> (String, String) {
    let version = solver::version();
    let count = rows.len();
    let proved = rows
        .iter()
        .filter(|r| r.verdict.outcome == Outcome::Proved)
        .count();
    let replayed = count - proved;
    let mut data = format!(
        "{{\n  \"z3\": {}, \"logic\": \"QF_BV\", \"premises_sat\": {count}, \"unsat\": {proved}, \"mutants_replayed\": {replayed},\n  \"checks\": [\n",
        json(version)
    );
    let mut md = format!(
        "# Spatial MIR to PISA-T\n\nZ3 {} checked {count} satisfiable premises in QF_BV. It proved {proved} obligations over all BV32 inputs. MIR and emulator replay confirmed {replayed} counterexamples.\n\nForward and backward checks cover successful MIR runs. NullGuards covers the complementary inputs. Backward checks the spatial refusal on commit networks. BypassCommit exercises raw reversal across that boundary.\n\n| Network | Schedule | Pipeline | Check | Instructions | RAM words | Premise | Negation | Replay | Query SHA-256 |\n|---|---|---|---|---:|---:|---|---|---|---|\n",
        cell(version)
    );
    for (index, row) in rows.iter().enumerate() {
        let Row {
            network,
            policy,
            pipeline,
            property,
            instructions,
            words,
            verdict,
        } = row;
        let digest = sha256::hex(verdict.query.as_bytes());
        let (answer, model) = match &verdict.outcome {
            Outcome::Proved => ("unsat", "null".to_string()),
            Outcome::Refuted(inputs) => {
                let values = inputs
                    .iter()
                    .map(|(name, v)| {
                        let Val::Bv(value) = v else { unreachable!() };
                        format!("{}: {value}", json(name))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                ("sat", format!("{{{values}}}"))
            }
            _ => unreachable!(),
        };
        let replay = answer == "sat";
        if index != 0 {
            data.push_str(",\n");
        }
        write!(
            data,
            "    {{\"network\": {}, \"schedule\": {}, \"pipeline\": {}, \"check\": {}, \"instructions\": {instructions}, \"ram_words\": {words}, \"premise\": \"sat\", \"negation\": \"{answer}\", \"replayed\": {replay}, \"inputs\": {model}, \"rlimit\": {}, \"query_sha256\": \"{digest}\"}}",
            json(network), json(policy), json(pipeline), json(property), verdict.rlimit
        ).unwrap();
        writeln!(
            md,
            "| {} | {} | {} | {} | {instructions} | {words} | sat | {answer} | {} | `{digest}` |",
            cell(network),
            cell(policy),
            cell(pipeline),
            cell(property),
            if replay { "MIR + emulator" } else { "—" },
        )
        .unwrap();
    }
    data.push_str("\n  ]\n}\n");
    (data, md)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_strings_and_table_cells() {
        assert_eq!(json("λ\t\n\0\"\\"), "\"λ\\u0009\\u000a\\u0000\\\"\\\\\"");
        assert_eq!(cell("a|b\n<&>\\`"), "a&#124;b &#60;&#38;&#62;&#92;&#96;");
    }
}
