use super::suite::Row;
use recant_smt::spatial_pisa::format::{cell, json};
use recant_smt::{cert::Outcome, model::Val, sha256, solver};
use std::fmt::Write;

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
