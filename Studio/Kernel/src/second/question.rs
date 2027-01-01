use super::{
    models::{self, Model},
    run::{answer, arguments, explain, issue, unknown, Call, Folder, Issue, Reply},
    store::State,
    wire::submit,
};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

pub struct Question<'a> {
    pub program: &'a Path,
    pub brief: &'a str,
    pub schema: &'a str,
    pub message: &'a str,
    pub effort: &'a str,
    pub limit: Duration,
}

impl Question<'_> {
    pub fn ask(&self, offered: &[Model], state: &mut State, now: u64, cancel: &AtomicBool) -> Result<Reply, Issue> {
        let folder = Folder::new(&[("brief.txt", self.brief), ("schema.json", self.schema)]).map_err(|_| issue("codex", ""))?;
        let mut last = issue("model", "");
        for model in models::order(offered, state.model.as_deref(), &state.refused, now) {
            let name = model.as_ref().map(|model| model.id.as_str());
            let output = loop {
                let args = arguments(&folder.0, name, models::effort(model.as_ref(), self.effort), &state.without);
                let (done, output) = submit(&Call { path: Some(self.program), args: &args, at: &folder.0.join("empty"), input: self.message, limit: self.limit, quiet: true }, cancel)?;
                match unknown(&output).filter(|name| !done && !state.without.contains(name)) {
                    Some(name) => state.without.push(name),
                    None => break if done { Ok(output) } else { Err(explain(&output)) },
                }
            };
            match output.and_then(|output| answer(&output)) {
                Ok(reply) => {
                    state.model = name.map(String::from);
                    if let Some(name) = name {
                        state.refused.remove(name);
                    }
                    return Ok(reply);
                }
                Err(found) if found.kind == "model" => {
                    if let Some(name) = name {
                        state.refused.insert(name.into(), now);
                    }
                    last = found;
                }
                Err(found) => return Err(found),
            }
        }
        Err(last)
    }
}
