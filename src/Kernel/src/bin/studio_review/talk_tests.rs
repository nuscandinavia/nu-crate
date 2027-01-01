use super::*;
use crate::talk::{self, Told};
use cue_kernel::second::note;

const KEEP: &str = "for a in \"$@\"; do case \"$a\" in developer_instructions=*) printf '%s' \"$a\" > brief;; esac; done;";

fn letter(room: &Room, rows: V) -> Place {
    let text = json!({"r": rows}).to_string();
    let answer = json!({"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": text}});
    room.place(&format!("{LOGIN} {KEEP} echo \"$@\" > args; cat > sent; cat <<'END'\n{answer}\nEND"))
}

fn said(room: &Room, rows: V) {
    fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": rows}).to_string()).unwrap();
}

fn item(song: &V, note: &str, more: V) -> V {
    with(&json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"], "auto": true, "note": note}), more)
}

fn told(place: &Place, ids: &[&str]) -> Vec<Told> {
    let mut seen = vec![];
    talk::run(place, None, ids, &AtomicBool::new(false), &mut |told| { seen.push(told); Ok(()) }).unwrap();
    seen
}

fn stay(room: &Room, songs: &[&V]) {
    room.journal(&songs.iter().map(|song| edit(song, song)).collect::<Vec<_>>());
}

#[test]
fn a_note_goes_alone_and_without_names() {
    let room = Room::new();
    let (a, b, c) = (room.analyzed(&song(1)), room.analyzed(&song(2)), with(&room.analyzed(&song(3)), json!({"protected": true})));
    let odd = with(&a, json!({"key": format!("{SECRET}@mail.com"), "genre": format!("/Users/{SECRET}"), "hot": {"A": 0.0, "B": 32.0, "C": 64.0, "E": 160.0, SECRET: 3.0}}));
    room.journal(&[edit(&a, &odd), edit(&b, &b), edit(&c, &c)]);
    let words = format!("The drop of {SECRET} title is at 1:36, see /{SECRET}/1.aiff or me@{SECRET}.com.\nNo H.");
    let past = json!({"more": [format!("{SECRET} artist starts late")], "past": ["C is early", format!("Which bar of {SECRET} title?")]});
    said(&room, json!([item(&a, &words, past), item(&b, "Answered", json!({"reply": "Thanks."})), item(&c, "Locked", json!({})), item(&b, "Waits", json!({"hold": "open"}))]));
    let place = letter(&room, json!([["1", "C moves to bar 49.", "C49", "E81", "-A", "-H", "key 8A", format!("genre {}", GARAGE.to_lowercase())]]));
    let seen = told(&place, &[]);
    assert_eq!(seen.iter().map(|told| told.stage).collect::<Vec<_>>(), ["astra", "done"], "{:?}", seen.last().unwrap().issue);
    let (sent, args, brief) = (room.read("sent"), room.read("args"), room.read("brief"));
    for text in [&sent, &args, &brief] {
        assert!(!text.contains(SECRET) && !text.contains(&*room.0.to_string_lossy()) && !text.contains('@') && !text.contains("Locked") && !text.contains("Waits"), "{text}");
    }
    assert_eq!(sent.lines().next(), Some("1 bpm 120, key -, genre other, 120 bars, cues A1 B17 C33 E81"));
    assert!(sent.contains("earlier \"C is early\" \"Which bar of the track?\"\nnote \"the track starts late\"\nnote \"The drop of the track is at 1:36, (bar 49) see or No H.\""), "{sent}");
    assert!(args.contains("--sandbox read-only") && args.contains("--ephemeral") && args.contains("model_reasoning_effort=\"low\"") && !args.contains("effort=\"high\"") && args.contains("--output-schema"));
    assert_eq!(serde_json::from_str::<String>(brief.strip_prefix("developer_instructions=").unwrap()).unwrap(), note::brief(note::ROLES));
    let found = &seen.last().unwrap().answers;
    assert_eq!((found.len(), found[0].id.as_str(), found[0].reply.as_str(), found[0].grid), (1, "1", "C moves to bar 49.", [120., 0.]));
    assert_eq!(json!(found[0].steps), json!([{"action": "Set C", "at": 96.0, "was": 64.0}, {"action": "Clear A", "was": 0.0},
        {"action": "Key", "text": "8A", "from": format!("{SECRET}@mail.com")}, {"action": "Genre", "text": GARAGE, "from": format!("/Users/{SECRET}")}]));
    assert!(!room.0.join("Data/reviews.json").exists());
}

#[test]
fn a_note_does_not_wait_for_a_review() {
    let room = Room::new();
    let a = room.analyzed(&song(1));
    stay(&room, &[&a]);
    said(&room, json!([item(&a, "The key is 8A", json!({}))]));
    let _busy = ReviewLock::take(room.0.join("Data/.review.lock")).unwrap();
    let last = told(&letter(&room, json!([["1", "The key becomes 8A.", "key Am"]])), &["1"]).pop().unwrap();
    assert_eq!((last.stage, last.answers[0].steps[0].text.as_deref()), ("done", Some("8A")));
}

#[test]
fn an_answer_that_does_not_fit_says_so() {
    let room = Room::new();
    let a = room.analyzed(&song(1));
    stay(&room, &[&a]);
    said(&room, json!([item(&a, "E later", json!({}))]));
    let reply = |orders: V| {
        let mut row = json!(["1", "Done."]);
        row.as_array_mut().unwrap().extend(orders.as_array().unwrap().clone());
        let found = told(&letter(&room, json!([row])), &["1"]).pop().unwrap().answers.remove(0);
        (found.reply, found.steps.into_iter().map(|step| step.action).collect::<Vec<_>>())
    };
    assert_eq!(reply(json!(["E905"])), ("E at bar 905 is outside this track. Nothing changed.".into(), vec![]));
    assert_eq!(reply(json!(["E89", "bpm 900"])), ("The BPM has to be between 20 and 400. The rest changes.".into(), vec!["Set E".into()]));
    assert_eq!(reply(json!(["key H", "genre nothing"])).0, "That key is not known. That genre is not in the list. Nothing changed.");
    assert_eq!(reply(json!(["E89", "open sesame"])), ("Part of the answer could not be read. The rest changes.".into(), vec!["Set E".into()]));
    assert_eq!(reply(json!(["bpm 60", "beat -1", "E89", "-B"])), ("Done.".into(), vec!["Set E".into(), "Clear B".into(), "Align bar".into(), "Change BPM".into()]));
    assert_eq!(reply(json!(["E81", "-H", "beat 4", "bpm 120", "key 7A", "genre DNB"])), ("Done.".into(), vec![]));
}

#[test]
fn one_note_about_several_tracks_is_written_once() {
    let room = Room::new();
    let songs: Vec<V> = (1..=3).map(|n| room.analyzed(&song(n))).collect();
    stay(&room, &songs.iter().collect::<Vec<_>>());
    said(&room, json!([item(&songs[0], "Wrong genre, this is garage", json!({})), item(&songs[1], "Wrong genre, this is garage", json!({})), item(&songs[2], "Alone", json!({}))]));
    let genre = format!("genre {GARAGE}");
    let last = told(&letter(&room, json!([["1", "Set.", genre], ["2", "Set.", genre]])), &["1", "2"]).pop().unwrap();
    let sent = room.read("sent");
    assert_eq!((last.stage, last.answers.len(), sent.matches("garage\"").count(), sent.matches("note for all").count(), sent.contains("Alone")), ("done", 2, 1, 1, false), "{sent}");
    assert!(sent.contains(&format!("\ngenres {}", GENRES[1..].join(", "))));
    assert_eq!(room.read("calls").lines().count(), 1);
    let half = told(&letter(&room, json!([["2", "Set.", genre]])), &["1", "2"]).pop().unwrap();
    assert_eq!((half.stage, half.answers.len(), half.issue.unwrap().kind), ("failed", 1, "answer"));
}

#[test]
fn a_failure_names_its_cause_and_nothing_goes_when_it_costs() {
    let room = Room::new();
    let a = room.analyzed(&song(1));
    stay(&room, &[&a]);
    said(&room, json!([item(&a, "E later", json!({}))]));
    let kind = |script: &str| told(&room.place(script), &["1"]).pop().unwrap().issue.unwrap().kind;
    assert_eq!(kind("[ \"$1\" = login ] && exit 1; echo sent > sent"), "signin");
    assert!(!room.0.join("sent").exists());
    let paid = Place { paid: false, ..room.place("[ \"$1\" = login ] && echo 'Logged in using an API key' && exit 0; echo sent > sent") };
    assert_eq!(told(&paid, &["1"]).pop().unwrap().issue.unwrap().kind, "paid");
    assert!(!room.0.join("sent").exists());
    assert_eq!(kind(&format!("{LOGIN} echo 'usage limit, try again at 5 PM.' >&2; exit 1")), "limit");
    assert_eq!(told(&room.bare(), &["1"]).pop().unwrap().issue.unwrap().kind, "missing");
    let none = told(&letter(&room, json!([])), &["9"]);
    assert_eq!((none.len(), none[0].stage, none[0].answers.len()), (1, "done", 0));
}

#[test]
fn a_canceled_note_ends_codex_at_once() {
    let room = Room::new();
    let a = room.analyzed(&song(1));
    stay(&room, &[&a]);
    said(&room, json!([item(&a, "E later", json!({}))]));
    let place = room.place(&format!("{LOGIN} sleep 30"));
    static STOP: AtomicBool = AtomicBool::new(false);
    let start = Instant::now();
    let calls = room.0.join("calls");
    thread::spawn(move || {
        while !calls.exists() { thread::sleep(Duration::from_millis(10)) }
        STOP.store(true, Ordering::Relaxed)
    });
    let mut stages = vec![];
    talk::run(&place, None, &["1"], &STOP, &mut |told| { stages.push(told.stage); Ok(()) }).unwrap();
    assert_eq!(stages, ["astra", "canceled"]);
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn the_roles_follow_the_profile() {
    for (name, want) in [("ZK", "A 16 before B, B 16 before C, C first drop, D 16 before E, E last drop, F 16 before D, G personal, H outro"),
        ("LINEAR", "A 16 before B, B 16 before C, C first drop, D 16 before E, E 16 before F, F last drop, G personal, H outro")] {
        let found = quiet::roles(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../Profiles/{name}.json"))).unwrap();
        assert_eq!(found, want);
    }
    assert_eq!(quiet::roles(Path::new("/nowhere")), None);
}

#[test]
fn a_review_leaves_notes_and_their_corrections_alone() {
    let room = Room::new();
    let songs: Vec<V> = (1..=4).map(|n| room.analyzed(&song(n))).collect();
    let dated = |song: &V, key: &str, date: f64| with(&edit(song, &with(song, json!({"key": key}))), json!({"date": date}));
    room.journal(&[dated(&songs[0], "8A", 10.5), dated(&songs[1], "8A", 20.5), dated(&songs[2], "8A", 30.5), edit(&songs[3], &songs[3])]);
    said(&room, json!([item(&songs[0], "Its key is 8A", json!({"reply": "Done.", "done": 10.5})), item(&songs[1], "Its key is 8A", json!({"reply": "Done.", "done": 11.0})), item(&songs[3], "Too late", json!({}))]));
    let place = Place { apart: true, ..room.place(&reply(json!([answer(1, &["key"], "agrees"), answer(2, &["key"], "agrees")]))) };
    assert_eq!(status(&place).unwrap().tracks.iter().filter(|row| row.waiting).map(|row| row.id.clone()).collect::<Vec<_>>(), ["2", "3"]);
    assert_eq!(runs(&place).pop().unwrap().stage, "done");
    let sent = room.read("sent");
    assert_eq!((sent.lines().count(), sent.contains("Too late")), (2, false), "{sent}");
}
