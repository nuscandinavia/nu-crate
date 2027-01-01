use serde_json::Value as V;
use std::collections::BTreeMap;

pub const AGAIN: u64 = 14 * 86400;
const FAMILIES: [&str; 4] = ["astra", "sol", "terra", "luna"];
const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub usual: bool,
    pub efforts: Vec<String>,
}

fn safe(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) && !id.starts_with('-')
}

pub fn list(answer: &V) -> Vec<Model> {
    answer["data"].as_array().into_iter().flatten().filter(|row| row["hidden"] != true).filter_map(|row| {
        let id = row["model"].as_str().or(row["id"].as_str()).filter(|id| safe(id))?;
        let efforts = row["supportedReasoningEfforts"].as_array().into_iter().flatten().filter_map(|part| part["reasoningEffort"].as_str().map(String::from)).collect();
        Some(Model { id: id.into(), usual: row["isDefault"] == true, efforts })
    }).collect()
}

fn rank(model: &Model) -> (usize, Vec<u32>) {
    let family = FAMILIES.iter().position(|name| model.id.contains(name)).map_or(0, |at| FAMILIES.len() - at);
    let version = model.id.split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()).collect();
    (family, version)
}

pub fn order(models: &[Model], worked: Option<&str>, refused: &BTreeMap<String, u64>, now: u64) -> Vec<Option<Model>> {
    let open = |model: &&Model| refused.get(&model.id).is_none_or(|at| at + AGAIN < now);
    let mut list: Vec<Model> = models.iter().filter(open).cloned().collect();
    list.sort_by(|a, b| rank(b).cmp(&rank(a)).then(b.usual.cmp(&a.usual)));
    if let Some(at) = list.iter().position(|model| worked == Some(&model.id)) {
        let newer = rank(&list[0]) > rank(&list[at]) && !refused.contains_key(&list[0].id);
        if !newer {
            let known = list.remove(at);
            list.insert(0, known);
        }
    }
    list.truncate(3);
    list.into_iter().map(Some).chain([None]).collect()
}

pub fn effort(model: Option<&Model>, wanted: &str) -> Option<&'static str> {
    nearest(&model?.efforts, wanted)
}

pub fn nearest(offered: &[String], wanted: &str) -> Option<&'static str> {
    let step = |name: &str| EFFORTS.iter().position(|effort| *effort == name);
    let goal = step(wanted)?;
    offered.iter().filter_map(|name| step(name)).min_by_key(|at| (at.abs_diff(goal), *at)).map(|at| EFFORTS[at])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_best_offered_model_comes_first() {
        let row = |id: &str, hidden: bool, usual: bool| json!({"id": id, "hidden": hidden, "isDefault": usual, "supportedReasoningEfforts": [{"reasoningEffort": "medium"}]});
        let models = list(&json!({"data": [row("gpt-6.2-sol", false, true), row("gpt-6.3-luna", false, false), row("gpt-6.3-astra", false, false), row("gpt-9-astra", true, false), row("--bad", false, false), row("gpt-6-astra", false, false)]}));
        let names = |worked: Option<&str>, refused: &[(&str, u64)], now: u64| {
            let refused = refused.iter().map(|(id, at)| (id.to_string(), *at)).collect();
            order(&models, worked, &refused, now).into_iter().map(|model| model.map_or("-".into(), |model| model.id)).collect::<Vec<_>>()
        };
        assert_eq!(names(None, &[], 0), ["gpt-6.3-astra", "gpt-6-astra", "gpt-6.2-sol", "-"]);
        assert_eq!(names(Some("gpt-6.2-sol"), &[("gpt-6.3-astra", 5), ("gpt-6-astra", 5)], 9), ["gpt-6.2-sol", "gpt-6.3-luna", "-"]);
        assert_eq!(names(Some("gpt-6.2-sol"), &[], 9)[0], "gpt-6.3-astra");
        assert_eq!(names(Some("gpt-6.2-sol"), &[("gpt-6.3-astra", 5)], 9 + AGAIN)[0], "gpt-6.2-sol");
        assert_eq!(order(&[], None, &BTreeMap::new(), 0), [None]);
        assert_eq!((effort(models.first(), "medium"), effort(None, "medium")), (Some("medium"), None));
    }

    #[test]
    fn an_effort_the_model_lacks_becomes_the_nearest_one() {
        let offered = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let all = offered(&["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        for name in ["low", "medium", "high", "xhigh"] {
            assert_eq!(nearest(&all, name), Some(name));
        }
        let few = offered(&["low", "medium", "high"]);
        assert_eq!((nearest(&few, "xhigh"), nearest(&offered(&["low", "high"]), "medium"), nearest(&offered(&["ultra"]), "high")), (Some("high"), Some("low"), None));
    }
}
