use super::*;
use cue_kernel::{
    correction::Step as Fix,
    second::{account, note::{self, Letter, Talk, Wish}, usage::Usage},
};

#[derive(Deserialize)]
struct Said {
    id: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    more: Vec<String>,
    #[serde(default)]
    past: Vec<String>,
    #[serde(default)]
    done: Option<f64>,
}

fn said(data: &Path) -> HashMap<String, Said> {
    fs::read(data.join("review-queue.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<V>(&bytes).ok())
        .and_then(|mut saved| Vec::<Said>::deserialize(saved["tracks"].take()).ok()).unwrap_or_default()
        .into_iter().filter(|item| item.note.is_some()).map(|item| (item.id.clone(), item)).collect()
}

pub fn part(data: &Path, jobs: &mut [Job]) {
    let said = said(data);
    for job in jobs.iter_mut().filter(|job| !job.fresh) {
        let done = said.get(&job.after.id).and_then(|item| item.done);
        job.apart = job.note.is_some() || done.is_some_and(|done| (done - job.date).abs() < 1e-6);
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Answer {
    pub id: String,
    pub uuid: String,
    pub reply: String,
    pub steps: Vec<Fix>,
    pub grid: [f64; 2],
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Told {
    pub stage: &'static str,
    pub answers: Vec<Answer>,
    pub issue: Option<Issue>,
}

fn fixes(song: &Song, letter: Letter) -> (String, Vec<Fix>) {
    let hot = song.hot();
    let (mut steps, mut odd, mut seen): (Vec<Fix>, Vec<String>, BTreeSet<char>) = (vec![], vec![], BTreeSet::new());
    if letter.unread {
        odd.push("Part of the answer could not be read.".into());
    }
    for wish in letter.wishes {
        match wish {
            Wish::Set(slot, bar) if seen.insert(slot) => {
                let at = song.first + ((bar - 1.) * 4.).round() * 60. / song.bpm;
                if !at.is_finite() || at < 0. || at >= song.duration {
                    odd.push(format!("{slot} at bar {} is outside this track.", number(bar)));
                } else if hot.get(&slot).is_none_or(|now| (now - at).abs() >= 0.002) {
                    steps.push(Fix { action: format!("Set {slot}"), at: Some(at), was: hot.get(&slot).copied(), ..Fix::default() });
                }
            }
            Wish::Clear(slot) if hot.contains_key(&slot) && seen.insert(slot) =>
                steps.push(Fix { action: format!("Clear {slot}"), was: hot.get(&slot).copied(), ..Fix::default() }),
            Wish::Beat(turn) if turn % 4 != 0 => {
                let at = song.first + turn.rem_euclid(4) as f64 * 60. / song.bpm;
                steps.push(Fix { action: "Align bar".into(), at: Some(at), was: Some(song.first), ..Fix::default() });
            }
            Wish::Bpm(bpm) if !(20. ..=400.).contains(&bpm) => odd.push("The BPM has to be between 20 and 400.".into()),
            Wish::Bpm(bpm) if (bpm - song.bpm).abs() >= 0.005 =>
                steps.push(Fix { action: "Change BPM".into(), at: Some(round(bpm, 2)), was: Some(song.bpm), ..Fix::default() }),
            Wish::Key(text) => match camelot(&text) {
                "" => odd.push("That key is not known.".into()),
                key if key == camelot(&song.key) => {}
                key => steps.push(Fix { action: "Key".into(), text: Some(key.into()), from: Some(song.key.clone()), ..Fix::default() }),
            },
            Wish::Genre(text) if text.trim().eq_ignore_ascii_case(song.genre.trim()) => {}
            Wish::Genre(text) => match GENRES.iter().find(|name| !name.is_empty() && name.eq_ignore_ascii_case(text.trim())).copied().unwrap_or(known(&GENRES, text.trim(), "")) {
                "" => odd.push("That genre is not in the list.".into()),
                genre if genre == song.genre => {}
                genre => steps.push(Fix { action: "Genre".into(), text: Some(genre.into()), from: Some(song.genre.clone()), ..Fix::default() }),
            },
            _ => {}
        }
    }
    steps.sort_by_key(|step| ["Set", "Cle", "Ali", "Cha", "Key", "Gen"].iter().position(|name| step.action.starts_with(name)));
    if odd.is_empty() {
        return (line(&letter.reply), steps);
    }
    odd.push(if steps.is_empty() { "Nothing changed." } else { "The rest changes." }.into());
    (line(&odd.join(" ")), steps)
}

fn orders(folder: &Path, model: Option<&str>, brief: &str) -> Vec<String> {
    let mut args = arguments(folder, model, "low");
    args.splice(1..1, ["-c".into(), "tools.experimental_request_user_input.enabled=false".into(), "-c".into(), format!("developer_instructions={}", json!(brief))]);
    args
}

fn refused(place: &Place, cancel: &AtomicBool) -> Option<Issue> {
    let paid = |text: &str| Some(issue("paid", text));
    match codex(place.codex.as_deref(), &["login".into(), "status".into()], Path::new("/"), "", cancel, Duration::from_secs(20)) {
        Ok((true, text)) if !place.paid && text.to_lowercase().contains("api key") => paid("Codex uses an API key here, which costs money. Allow it in Settings › Analysis."),
        Ok((true, _)) if place.paid => None,
        Ok((true, _)) => match account::read(place.codex.as_deref()?, cancel) {
            Ok(account) if account.costs() => paid("Codex bills this account by use, which costs money. Allow it in Settings › Analysis."),
            Ok(_) => None,
            Err(found) => Some(found),
        },
        Ok((false, _)) => Some(explain("not logged in")),
        Err(found) => Some(found),
    }
}

fn question(rows: &[(&Job, &Option<Measured>)], said: &HashMap<String, Said>) -> String {
    let talks: Vec<Talk> = rows.iter().map(|(job, _)| {
        let song = &job.after;
        let told = |text: &String| song.spoken(text).map(|text| note::timed(&text, song.bpm, song.first));
        let item = said.get(&song.id);
        let earlier = item.map(|item| item.more.as_slice()).unwrap_or_default();
        let past = item.map(|item| item.past.as_slice()).unwrap_or_default();
        Talk {
            past: match past { [note, reply] => told(note).zip(song.spoken(reply)), _ => None },
            notes: earlier.iter().rev().take(4).rev().filter_map(told).chain(job.note.iter().map(|text| note::timed(text, song.bpm, song.first))).collect(),
        }
    }).collect();
    let shared = rows.len() > 1 && talks.iter().all(|talk| talk.notes == talks[0].notes);
    let mut lines: Vec<String> = rows.iter().zip(&talks).enumerate().map(|(n, ((job, heard), talk))| {
        let song = &job.after;
        note::sheet(n + 1, song.bar(song.duration) - 1., &json!(song.layout(true)), &json!(heard), talk, !shared)
    }).collect();
    if shared {
        lines.extend(talks[0].notes.iter().map(|text| format!("note for all {}", json!(text))));
    }
    if talks.iter().any(|talk| note::styled(&talk.notes.join(" "), &GENRES)) {
        lines.push(format!("genres {}", GENRES[1..].join(", ")));
    }
    lines.join("\n")
}

fn ask(place: &Place, model: Option<&str>, roles: &str, input: &str, cancel: &AtomicBool) -> std::result::Result<(BTreeMap<usize, Letter>, Count), Issue> {
    let folder = runner::Folder::new(&[("brief.txt", note::BASE), ("schema.json", &note::schema().to_string())]).map_err(|_| issue("codex", "The note could not be prepared."))?;
    let (done, output) = codex(place.codex.as_deref(), &orders(&folder.0, model, &note::brief(roles)), &folder.0.join("empty"), input, cancel, place.limit)?;
    let events = || output.lines().filter_map(|row| serde_json::from_str::<V>(row).ok());
    if !done || events().any(|event| event["type"] == "turn.failed") {
        return Err(explain(&output));
    }
    let text = events().filter(|event| event["type"] == "item.completed" && event["item"]["type"] == "agent_message")
        .filter_map(|event| event["item"]["text"].as_str().map(String::from)).last().unwrap_or_default();
    Ok((note::decode(&text), runner::count(&output)))
}

pub fn run(place: &Place, roles: Option<String>, ids: &[&str], cancel: &AtomicBool, show: &mut dyn FnMut(Told) -> Result<()>) -> Result<()> {
    let (issue, ready) = thread::scope(|scope| {
        let check = scope.spawn(|| refused(place, cancel));
        let ready = (|| -> Result<_> {
            let jobs: Vec<Job> = plan(&place.data, place.letters)?.jobs.into_iter()
                .filter(|job| job.note.is_some() && !job.fresh && !job.after.protected && (ids.is_empty() || ids.contains(&&*job.after.id))).collect();
            let mut library = Library::of(place);
            let heard: Vec<Option<Measured>> = jobs.iter().map(|job| library.find(&job.after).ok().and_then(|found| measure(job, &found, ""))).collect();
            Ok((jobs, heard))
        })();
        (check.join().unwrap_or_else(|_| Some(explain(""))), ready)
    });
    let (jobs, heard) = ready?;
    let (said, mut issue) = (said(&place.data), issue);
    let mut kinds: Vec<(Letters, Vec<usize>)> = vec![];
    for (i, job) in jobs.iter().enumerate() {
        match kinds.iter_mut().find(|kind| kind.0 == job.letters) {
            Some(kind) => kind.1.push(i),
            None => kinds.push((job.letters, vec![i])),
        }
    }
    let mut answers = vec![];
    let mut model = Some(place.model.as_deref().unwrap_or(MODEL));
    for (own, group) in kinds.iter().flat_map(|(own, list)| list.chunks(BATCH).map(|group| (*own, group))) {
        if issue.is_some() || cancel.load(Ordering::Relaxed) {
            break;
        }
        show(Told { stage: "astra", answers: answers.clone(), issue: None })?;
        let rows: Vec<_> = group.iter().map(|i| (&jobs[*i], &heard[*i])).collect();
        let input = question(&rows, &said);
        let roles = match &roles {
            Some(roles) => spoken(roles, place.letters.turn(own)),
            None => spoken(note::ROLES, Letters::ZK.turn(own)),
        };
        let mut found = ask(place, model, &roles, &input, cancel);
        if model.is_some() && found.as_ref().is_err_and(|found| found.kind == "model") {
            model = None;
            found = ask(place, model, &roles, &input, cancel);
        }
        match found {
            Ok((mut letters, count)) => {
                let _ = Usage::change(&place.data, |usage| usage.note(rows.len(), count));
                for (n, (job, _)) in rows.iter().enumerate() {
                    let song = &job.after;
                    let Some(letter) = letters.remove(&(n + 1)) else {
                        issue = Some(self::issue("answer", "Codex left a note unanswered. Retry sends it again."));
                        continue;
                    };
                    let (reply, steps) = fixes(song, letter);
                    answers.push(Answer { id: song.id.clone(), uuid: song.uuid.clone(), reply, steps, grid: [song.bpm, song.first] });
                }
            }
            Err(found) => issue = Some(found),
        }
    }
    let stage = match &issue {
        _ if cancel.load(Ordering::Relaxed) => "canceled",
        Some(found) if found.kind == "canceled" => "canceled",
        Some(_) => "failed",
        None => "done",
    };
    show(Told { stage, answers, issue: issue.filter(|found| found.kind != "canceled") })
}
