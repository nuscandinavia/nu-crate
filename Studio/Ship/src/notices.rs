use crate::{read, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const MIT: &str = include_str!("mit.txt");

fn json_at(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn linked(meta: &Value) -> Vec<&Value> {
    let list = |v: &Value| -> Vec<Value> { v.as_array().cloned().unwrap_or_default() };
    let nodes: BTreeMap<&str, &Value> = meta["resolve"]["nodes"].as_array().into_iter().flatten().map(|n| (text(&n["id"]), n)).collect();
    let mut open = vec![text(&meta["resolve"]["root"]).to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(id) = open.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        for dep in nodes.get(id.as_str()).map(|n| list(&n["deps"])).unwrap_or_default() {
            if list(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                open.push(text(&dep["pkg"]).to_owned());
            }
        }
    }
    meta["packages"].as_array().into_iter().flatten().filter(|p| seen.contains(text(&p["id"]))).collect()
}

fn found(folder: &Path, license: &str) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|items| items.flatten().map(|i| i.path()).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    all.sort();
    let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().to_uppercase();
    let is = |p: &PathBuf| ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"].iter().any(|w| name(p).starts_with(w));
    all.retain(is);
    if license.contains("MIT") && !license.contains(" AND ") {
        let mit: Vec<PathBuf> = all.iter().filter(|p| name(p).contains("MIT")).cloned().collect();
        if !mit.is_empty() {
            all.retain(|p| mit.contains(p) || name(p).starts_with("NOTICE"));
        }
    }
    all
}

fn plain(bytes: &[u8]) -> String {
    let all = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    all.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_matches('\n').to_owned()
}

pub fn table(list: &Path, out: &Path) -> Result<()> {
    let list = json_at(list)?;
    let mut rows = String::from("# Third-party licenses\n\nThis list covers the default build from source. In Settings › About › Licenses, choose Show licenses to read the notices for the installed build. The optional engine has separate terms. Demucs weights are a separate download. Run `./ship.sh licenses` to regenerate this table.\n\n| Part | Version | License |\n| --- | --- | --- |\n");
    for part in list["parts"].as_array().into_iter().flatten().filter(|part| part["name"] != "NU CRATE") {
        rows += &format!("| {} | {} | {} |\n", text(&part["name"]), text(&part["version"]), text(&part["license"]));
    }
    std::fs::write(out, rows).map_err(|e| format!("{}: {e}", out.display()))
}

pub fn write(out: &Path, extra: &Path, metas: &[&str]) -> Result<()> {
    let extra_at = extra.parent().unwrap_or(Path::new("."));
    let extra = json_at(extra)?;
    let shared: BTreeMap<String, String> = extra["shared"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(license, file)| Ok((license.clone(), plain(&read(&extra_at.join(text(file)))?))))
        .collect::<Result<_>>()?;
    let mut texts: Vec<String> = Vec::new();
    let mut put = |body: String| {
        texts.iter().position(|t| *t == body).unwrap_or_else(|| {
            texts.push(body);
            texts.len() - 1
        })
    };
    let mut parts: BTreeMap<String, Value> = BTreeMap::new();
    let mut bare = Vec::new();
    let mut roots: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut inside = BTreeSet::new();
    for meta in metas {
        let meta = json_at(Path::new(meta))?;
        for p in meta["parts"].as_array().into_iter().flatten() {
            let at: Vec<usize> = p["texts"].as_array().into_iter().flatten().filter_map(|n| meta["texts"][n.as_u64()? as usize].as_str()).map(|t| put(t.to_owned())).collect();
            let mut row = p.clone();
            row["texts"] = json!(at);
            parts.insert(format!("{} {}", text(&p["name"]).to_lowercase(), text(&p["version"])), row);
        }
        for p in meta["packages"].as_array().into_iter().flatten() {
            let folder = Path::new(text(&p["manifest_path"])).parent().unwrap_or(Path::new("")).to_path_buf();
            roots.insert(text(&p["name"]).to_owned(), folder);
        }
        for p in linked(&meta) {
            let (name, version, license) = (text(&p["name"]), text(&p["version"]), text(&p["license"]));
            let folder = Path::new(text(&p["manifest_path"])).parent().unwrap_or(Path::new("")).to_path_buf();
            inside.insert(name.to_owned());
            if p["source"].is_null() {
                continue;
            }
            let mut bodies: Vec<String> = found(&folder, license).iter().map(|f| read(f).map(|b| plain(&b))).collect::<Result<_>>()?;
            if bodies.is_empty() {
                if let Some(body) = shared.get(license) {
                    bodies.push(body.clone());
                } else if license.contains("MIT") {
                    let by: Vec<&str> = p["authors"].as_array().into_iter().flatten().map(|a| text(a).split(" <").next().unwrap_or("")).collect();
                    let by = if by.is_empty() { format!("the {name} authors") } else { by.join(", ") };
                    bodies.push(plain(MIT.replace("{by}", &by).as_bytes()));
                } else {
                    bare.push(format!("{name} {version} ({license})"));
                }
            }
            let at: Vec<usize> = bodies.into_iter().map(&mut put).collect();
            parts.insert(format!("{} {version}", name.to_lowercase()), json!({"name": name, "version": version, "license": license, "texts": at}));
        }
    }
    for p in extra["parts"].as_array().into_iter().flatten() {
        let name = text(&p["name"]);
        if p["when"].as_str().is_some_and(|w| !inside.contains(w)) {
            continue;
        }
        let base = match text(&p["beside"]) {
            "" => extra_at.to_path_buf(),
            other => match roots.get(other) {
                Some(folder) => folder.clone(),
                None => return Err(format!("{other} was not found for {name}")),
            },
        };
        let mut at = Vec::new();
        for file in p["files"].as_array().into_iter().flatten() {
            let path = text(file);
            let set = |name: &str| path.strip_prefix(&format!("${name}/")).map(|rest| PathBuf::from(std::env::var(name).unwrap_or_default()).join(rest));
            let path = set("TOOLCHAIN").or_else(|| set("RESOURCES")).unwrap_or_else(|| base.join(path));
            at.push(put(plain(&read(&path)?)));
        }
        if at.is_empty() {
            bare.push(name.to_owned());
        }
        parts.insert(name.to_lowercase(), json!({"name": name, "version": p["version"], "license": p["license"], "texts": at}));
    }
    if !bare.is_empty() {
        return Err(format!("No license text for: {}", bare.join(", ")));
    }
    let count = parts.len();
    let all = json!({"about": extra["about"], "source": extra["source"], "parts": parts.into_values().collect::<Vec<_>>(), "texts": texts});
    std::fs::write(out, serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{count} parts with their licenses");
    if inside.iter().any(|name| name.starts_with("rbl-")) {
        return Err("Unexpected dependency in the USB helper. Check the linked licenses.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_names_every_part_of_others() {
        let room = std::env::temp_dir().join(format!("ship-table-{}", std::process::id()));
        std::fs::create_dir_all(&room).unwrap();
        let (list, out) = (room.join("list.json"), room.join("out.md"));
        let part = |name: &str, license: &str| json!({"name": name, "version": "1", "license": license, "texts": [0]});
        std::fs::write(&list, json!({"parts": [part("a", "MIT"), part("NU CRATE", "Apache-2.0"), part("b", "ISC")]}).to_string()).unwrap();
        table(&list, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        std::fs::remove_dir_all(&room).unwrap();
        assert!(text.contains("Settings › About › Licenses"), "{text}");
        assert!(text.ends_with("| --- | --- | --- |\n| a | 1 | MIT |\n| b | 1 | ISC |\n"), "{text}");
    }
}
