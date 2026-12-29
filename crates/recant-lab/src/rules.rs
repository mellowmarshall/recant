use crate::normalize::{equality_target, number};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Number, Value};
use std::cmp::Ordering;

pub(crate) struct Rule {
    pub reason: String,
    all: Vec<Condition>,
}

struct Condition {
    aliases: Vec<String>,
    predicate: Predicate,
}

enum Predicate {
    Eq(Value),
    Contains(String),
    Gte(Number),
    Lte(Number),
    Gt(Number),
    Lt(Number),
}

fn folded(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn threshold(value: &Value) -> Result<Number> {
    match value {
        Value::Number(n) => number(n, true),
        Value::String(s) => number(
            &s.trim().parse().context("invalid numeric threshold")?,
            true,
        ),
        _ => bail!("invalid numeric threshold"),
    }
}

fn compare(left: &Number, right: &Number) -> Ordering {
    if left.is_f64() || right.is_f64() {
        let float = |n: &Number| {
            n.as_f64().unwrap_or_else(|| {
                if n.as_str().starts_with('-') {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            })
        };
        return float(left).total_cmp(&float(right));
    }
    let (a, b) = (left.as_str(), right.as_str());
    let magnitude = (a.len(), a).cmp(&(b.len(), b));
    match (a.starts_with('-'), b.starts_with('-')) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => magnitude.reverse(),
        (false, false) => magnitude,
    }
}

impl Condition {
    fn parse(value: &Value) -> Result<Self> {
        let fields = value.as_object().context("condition must be an object")?;
        let field = fields.get("field").context("missing field")?;
        let names = match field {
            Value::Array(items) => items.as_slice(),
            _ => std::slice::from_ref(field),
        };
        ensure!(!names.is_empty(), "empty alias list");
        let mut aliases = Vec::with_capacity(names.len());
        for item in names {
            let key = item
                .as_str()
                .context("field must be a string or string array")?
                .trim();
            ensure!(!key.is_empty(), "empty field");
            aliases.push(key.to_lowercase());
        }
        ensure!(fields.len() == 2, "expected exactly one match operator");
        let (op, target) = fields
            .iter()
            .find(|(key, _)| *key != "field")
            .context("missing operator")?;
        let predicate = match op.as_str() {
            "eq" => Predicate::Eq(equality_target(target)?),
            "contains" => {
                let needle = folded(target.as_str().context("contains requires a string")?);
                ensure!(!needle.is_empty(), "empty contains pattern");
                Predicate::Contains(needle)
            }
            "gte" => Predicate::Gte(threshold(target)?),
            "lte" => Predicate::Lte(threshold(target)?),
            "gt" => Predicate::Gt(threshold(target)?),
            "lt" => Predicate::Lt(threshold(target)?),
            _ => bail!("unknown match rule operator {op}"),
        };
        Ok(Self { aliases, predicate })
    }

    fn matches(&self, params: &Value) -> bool {
        let Some(value) = self.aliases.iter().find_map(|key| params.get(key)) else {
            return false;
        };
        match &self.predicate {
            Predicate::Eq(target) => match (value, target) {
                (Value::String(a), Value::String(b)) => a.trim().to_lowercase() == b.to_lowercase(),
                _ => value == target,
            },
            Predicate::Contains(needle) => {
                value.as_str().is_some_and(|s| folded(s).contains(needle))
            }
            Predicate::Gte(n) => value.as_number().is_some_and(|a| compare(a, n).is_ge()),
            Predicate::Lte(n) => value.as_number().is_some_and(|a| compare(a, n).is_le()),
            Predicate::Gt(n) => value.as_number().is_some_and(|a| compare(a, n).is_gt()),
            Predicate::Lt(n) => value.as_number().is_some_and(|a| compare(a, n).is_lt()),
        }
    }
}

impl Rule {
    fn parse(value: &Value, index: usize) -> Result<Self> {
        let fields = value.as_object().context("rule must be an object")?;
        ensure!(
            fields.keys().all(|s| matches!(s.as_str(), "name" | "all")),
            "unknown rule field"
        );
        let conditions = value["all"].as_array().context("expected an all array")?;
        ensure!(!conditions.is_empty(), "empty match rule");
        let reason = match fields.get("name") {
            None => format!("rule:rule_{index}"),
            Some(Value::String(name)) if !name.trim().is_empty() => format!("rule:{name}"),
            _ => bail!("name must be a nonempty string"),
        };
        let all = conditions
            .iter()
            .enumerate()
            .map(|(i, c)| Condition::parse(c).with_context(|| format!("all[{i}]")))
            .collect::<Result<_>>()?;
        Ok(Self { reason, all })
    }

    pub fn matches(&self, params: &Value) -> bool {
        self.all.iter().all(|condition| condition.matches(params))
    }
}

pub(crate) fn parse(measured: &Value) -> Result<Vec<Rule>> {
    let Some(rules) = measured.get("match_rules") else {
        return Ok(vec![]);
    };
    rules
        .as_array()
        .context("match_rules must be an array")?
        .iter()
        .enumerate()
        .map(|(i, rule)| Rule::parse(rule, i).with_context(|| format!("match_rules[{i}]")))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{check_retry, init, log_card, stats};
    use serde_json::{Value, json};
    use std::fs;
    use tempfile::tempdir;

    fn card(rules: Value) -> Value {
        json!({
            "card_id":"D-2", "kind":"DEAD", "domain":"simulation", "title":"Probe pair",
            "summary":"Pair failed", "reopen_condition":"Retest after switching probes",
            "measured":{"match_rules":rules}
        })
    }

    #[test]
    fn invalid_rules_cannot_enter_the_store() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        init(root).unwrap();
        for rules in [
            json!({}),
            json!(null),
            json!([false]),
            json!([{"all":[]}]),
            json!([{"all":[{}]}]),
            json!([{"all":[{"field":"x","eq":true,"lte":1}]}]),
            json!([{"all":[{"field":["x",null],"eq":1}]}]),
            json!([{"all":[{"field":"x","gte":"NaN"}]}]),
            json!([{"all":[{"field":"x","lt":"1e999"}]}]),
            json!([{"all":[{"field":"x","contains":[] }]}]),
            json!([{"all":[{"field":"x","eq":1},{"field":"y","unknown":2}]}]),
        ] {
            let err = log_card(root, card(rules), None).unwrap_err();
            assert!(err.to_string().contains("match_rules"), "{err:#}");
        }
        assert!(fs::read(root.join("lab_cards.jsonl")).unwrap().is_empty());
        assert!(!root.join("cards/D-2.json").exists());
        assert_eq!(stats(root).unwrap()["cards"], 0);
    }

    #[test]
    fn numeric_equality_in_arrays_survives_card_storage() {
        let dir = tempdir().unwrap();
        let rule = json!([{"all":[{"field":"pair","eq":[1.0, 2]}]}]);
        log_card(dir.path(), card(rule), None).unwrap();
        for (pair, blocked) in [(json!([1, 2]), true), (json!([1, 3]), false)] {
            let result = check_retry(dir.path(), "simulation", &json!({"pair":pair}), &[]).unwrap();
            assert_eq!(result["blocked"], blocked);
        }
    }
}
