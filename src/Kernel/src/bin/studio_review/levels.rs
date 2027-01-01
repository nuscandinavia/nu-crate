const SERVER: &str = r#"if [ "$1" = app-server ]; then
  echo x >> servers
  used=$(wc -l < servers | tr -d ' ')
  while read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
    case "$line" in
      *account/read*) printf '{"id":%s,"result":{"account":{"type":"chatgpt","planType":"plus"}}}\n' "$id" ;;
      *rateLimits*) printf '{"id":%s,"result":{"rateLimits":{"primary":{"usedPercent":%s,"windowDurationMins":10080,"resetsAt":9999999999},"secondary":null,"rateLimitReachedType":null}}}\n' "$id" "$used" ;;
      *model/list*) printf '{"id":%s,"result":{"data":[{"id":"gpt-6.3-astra","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}]}]}}\n' "$id" ;;
      *'"id":'*) printf '{"id":%s,"result":{}}\n' "$id" ;;
    esac
  done
  exit 0
fi"#;

fn told(rows: &[V]) -> String {
    let text = json!({"type": "item.completed", "item": {"type": "agent_message", "text": response(json!(rows))}});
    format!("{text}\n{}", json!({"type": "turn.completed", "usage": {"input_tokens": 1000, "cached_input_tokens": 400, "output_tokens": 50}}))
}

fn turns(first: &[V], last: usize, then: &[V]) -> String {
    format!("{SERVER}\n{LOGIN} n=$(wc -l < calls | tr -d ' '); echo \"$@\" > args$n; for a in \"$@\"; do case \"$a\" in model_instructions_file=*) cat \"$(printf '%s' \"${{a#*=}}\" | tr -d '\"')\" > brief$n;; esac; done; cat > sent$n\nif [ $n -gt {last} ]; then cat <<'END'\n{}\nEND\nelse cat <<'END'\n{}\nEND\nfi", told(then), told(first))
}

fn edited(room: &Room, count: usize) -> Vec<V> {
    let songs: Vec<V> = (1..=count).map(|id| room.analyzed(&song(id))).collect();
    room.journal(&songs.iter().map(|song| edit(song, &with(song, json!({"key": "8A"})))).collect::<Vec<_>>());
    songs
}

fn asked(room: &Room, n: usize) -> (usize, String) {
    let args = room.read(&format!("args{n}"));
    (room.read(&format!("sent{n}")).lines().count(), args.split("model_reasoning_effort=\"").nth(1).unwrap().split('"').next().unwrap().into())
}

fn answers(verdict: &str) -> Vec<V> {
    (1..=25).map(|n| answer(n, &["key"], verdict)).collect()
}

#[test]
fn thorough_asks_few_at_a_time_and_checks_disagreements_twice() {
    let room = Room::new();
    edited(&room, 10);
    let place = Place { level: Level::Thorough, ..room.place(&turns(&answers("disagrees"), 2, &answers("agrees"))) };
    let last = runs(&place).pop().unwrap();
    assert_eq!((last.stage, room.read("calls").lines().count(), last.send), ("done", 4, 0), "{:?}", last.issue);
    let xhigh = || String::from("xhigh");
    assert_eq!([1, 2, 3, 4].map(|n| asked(&room, n)), [(8, xhigh()), (2, xhigh()), (8, xhigh()), (2, xhigh())]);
    for row in &last.tracks {
        let second = row.astra.as_ref().unwrap();
        assert_eq!((second.verdict, second.reason.as_str()), (Verdict::Unsure, "Two checks differ. Because key."));
    }
    for n in 1..=4 {
        assert!(!room.read(&format!("sent{n}")).contains(SECRET));
    }
    assert_eq!(runs(&place).len(), 2);
    assert_eq!(room.read("calls").lines().count(), 4);
    let room = Room::new();
    edited(&room, 3);
    let place = Place { level: Level::Thorough, ..room.place(&turns(&answers("disagrees"), 9, &[])) };
    let last = runs(&place).pop().unwrap();
    assert_eq!((room.read("calls").lines().count(), last.tracks[0].astra.as_ref().unwrap().verdict), (2, Verdict::Disagrees));
}

#[test]
fn a_failed_second_check_keeps_the_first_answer() {
    let room = Room::new();
    edited(&room, 2);
    let place = Place { level: Level::Thorough, ..room.place(&turns(&answers("disagrees"), 1, &[]).replace("else cat", "exit 1; else cat").replacen("then cat", "then exit 1; cat", 1)) };
    let last = runs(&place).pop().unwrap();
    assert_eq!((last.stage, last.tracks[0].astra.as_ref().unwrap().verdict, room.read("calls").lines().count()), ("done", Verdict::Disagrees, 2), "{:?}", last.issue);
}

#[test]
fn the_usual_stop_asks_as_before() {
    let room = Room::new();
    edited(&room, 30);
    let place = room.place(&turns(&answers("disagrees"), 9, &[]));
    assert_eq!(runs(&place).pop().unwrap().stage, "done");
    assert_eq!((room.read("calls").lines().count(), asked(&room, 1), asked(&room, 2)), (2, (25, "high".into()), (5, "high".into())));
}

#[test]
fn no_question_mixes_letters_at_any_stop() {
    for level in [Level::Manual, Level::Unsure, Level::Always, Level::Thorough] {
        let room = Room::new();
        let [zk, linear] = both();
        let full = json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 192.0, "D": 224.0, "E": 256.0}, "duration": 400.0});
        let moved = json!({"hot": {"A": 0.0, "B": 32.0, "C": 64.0, "F": 200.0, "D": 232.0, "E": 264.0}});
        let songs: Vec<V> = (1..=12).map(|id| room.analyzed(&with(&song(id), full.clone()))).collect();
        room.journal(&songs.iter().enumerate().map(|(n, song)| {
            let own = if n % 3 == 0 { linear } else { zk };
            edit(&relettered(song, own), &relettered(&with(song, moved.clone()), own))
        }).collect::<Vec<_>>());
        let rows: Vec<V> = (1..=25).map(|n| answer(n, &["cues"], "agrees")).collect();
        let place = Place { letters: linear, level, ..room.place(&turns(&rows, 9, &[])) };
        assert_eq!(runs(&place).pop().unwrap().stage, "done");
        let calls = room.read("calls").lines().count();
        let last = |n: usize| room.read(&format!("sent{n}")).lines().map(|row| row.split('|').nth(1).unwrap().contains(",F133")).collect::<Vec<_>>();
        let mut seen: Vec<(bool, usize)> = (1..=calls).map(|n| {
            let rows = last(n);
            assert!(rows.windows(2).all(|pair| pair[0] == pair[1]), "{level:?} {rows:?}");
            assert_eq!(room.read(&format!("brief{n}")), wire::brief(place.rules(if rows[0] { linear } else { zk }).as_deref()));
            (rows[0], rows.len())
        }).collect();
        seen.sort_unstable();
        assert_eq!(seen, if level.twice() { vec![(false, 8), (false, 8), (true, 4), (true, 4)] } else { vec![(false, 8), (true, 4)] }, "{level:?}");
    }
}

#[test]
fn a_note_keeps_its_low_effort_at_every_stop() {
    for level in [Level::Manual, Level::Unsure, Level::Always, Level::Thorough] {
        let room = Room::new();
        let songs: Vec<V> = (1..=2).map(|id| room.analyzed(&song(id))).collect();
        room.journal(&songs.iter().map(|song| edit(song, song)).collect::<Vec<_>>());
        let row = |song: &V, note: V| json!({"id": song["id"], "uuid": song["uuid"], "stamp": song["stamp"], "auto": true, "note": note});
        fs::write(room.0.join("Data/review-queue.json"), json!({"version": 1, "tracks": [row(&songs[0], V::Null), row(&songs[1], json!("Is the drop right?"))]}).to_string()).unwrap();
        let rows = [answer(1, &["bpm", "grid", "cues"], "agrees")];
        let place = Place { level, apart: true, ..room.place(&turns(&rows, 9, &[])) };
        let mut last = None;
        run(&place, Reach::Queued, &AtomicBool::new(false), &mut |report| { last = Some(report); Ok(()) }).unwrap();
        let depth = level.depth();
        assert_eq!((last.unwrap().stage, asked(&room, 1), room.read("calls").lines().count()), ("done", (1, depth.effort.into()), 1));
        assert!(!room.read("sent1").contains("note"));
        let mut told = vec![];
        talk::run(&place, None, &[], &AtomicBool::new(false), &mut |found| { told.push(found.stage); Ok(()) }).unwrap();
        assert_eq!((told[0], asked(&room, 2).1.as_str(), room.read("calls").lines().count()), ("astra", "low", 2));
        assert!(room.read("sent2").contains("Is the drop right?"));
        let kept: V = serde_json::from_str(&room.read("Data/usage.json")).unwrap();
        assert_eq!(kept["rows"][1], json!([4, 1, 1000, 400, 50]));
    }
}

#[test]
fn the_plan_is_read_around_the_questions_and_only_counts_are_kept() {
    let room = Room::new();
    edited(&room, 4);
    let place = Place { level: Level::Thorough, meter: true, ..room.place(&turns(&answers("agrees"), 9, &[])) };
    assert_eq!(runs(&place).pop().unwrap().stage, "done");
    assert_eq!((asked(&room, 1), room.read("servers").lines().count()), ((4, "high".into()), 2));
    let kept: V = serde_json::from_str(&room.read("Data/usage.json")).unwrap();
    let kind = if USUAL == Level::Manual { 0 } else { 3 };
    assert_eq!(kept, json!({"version": 1, "rows": [[kind, 4, 1000, 400, 50]], "seen": [0, 0], "plan": "plus 10080", "moved": [940.0, 1.0, 1.0]}));
    assert_eq!((runs(&place).len(), room.read("servers").lines().count()), (2, 2));
}
