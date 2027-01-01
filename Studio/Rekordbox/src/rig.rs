use crate::db::{self, Row, Val};
use crate::guard;
use crate::hash;
use crate::layout;
use crate::place;
use crate::py::Ask;
use crate::say::HEARD;
use crate::snapshot;
use crate::tracks;
use crate::trouble::Res;
use crate::xml::TREE;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const WHEN: &str = "2026-05-04 12:30:15.250 +00:00";

const WHOLE: &str = "BPM Length Rating Kind InMsec InFrame InMpegFrame InMpegAbs OutMsec OutFrame OutMpegFrame OutMpegAbs Color ColorTableIndex ActiveLoop BeatLoopSize CueMicrosec Seq TrackNo DiscNo Attribute usn rb_local_usn Analysed Size int_1 int_2 rb_cue_count FileType FileSize ContentLink ReleaseYear BitRate BitDepth SampleRate DJPlayCount SortKey rb_data_status rb_local_data_status rb_local_synced Disable InfoOrder";

pub struct Rig {
    pub root: PathBuf,
}

pub fn uuid(id: &str) -> String {
    format!("{id:0>8}-1111-4222-8333-{id:0>12}")
}

pub fn rel(id: &str) -> String {
    let own = uuid(id);
    format!("/PIONEER/USBANLZ/{}/{}/ANLZ0000.DAT", &own[..3], &own[3..])
}

pub fn grid(from: u32, count: usize) -> Vec<(u16, u16, u32)> {
    (0..count).map(|n| (n as u16 % 4 + 1, 12800, from + (n as f64 * 468.75).round() as u32)).collect()
}

pub fn beats(from: u32, count: usize) -> Value {
    grid(from, count).iter().map(|(n, _, ms)| json!([n, ms])).collect()
}

fn part(tag: &[u8; 4], head: &[u8], body: &[u8]) -> Vec<u8> {
    let start = 12 + head.len() as u32;
    [&tag[..], &start.to_be_bytes(), &(start + body.len() as u32).to_be_bytes(), head, body].concat()
}

fn whole(parts: &[Vec<u8>]) -> Vec<u8> {
    let body = parts.concat();
    [&b"PMAI"[..], &28u32.to_be_bytes(), &(28 + body.len() as u32).to_be_bytes(), &[0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0], &body].concat()
}

fn named(path: &str) -> Vec<u8> {
    let body: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect();
    part(b"PPTH", &(body.len() as u32).to_be_bytes(), &body)
}

pub fn dat(path: &str, beats: &[(u16, u16, u32)], slots: &[u32]) -> Vec<u8> {
    let body: Vec<u8> = beats.iter().flat_map(|(n, bpm, ms)| [&n.to_be_bytes()[..], &bpm.to_be_bytes(), &ms.to_be_bytes()].concat()).collect();
    let grid = part(b"PQTZ", &[&[0; 4][..], &[0, 8, 0, 0], &(beats.len() as u32).to_be_bytes()].concat(), &body);
    let cues: Vec<u8> = slots.iter().flat_map(|slot| part(b"PCPT", &[&slot.to_be_bytes()[..], &[7; 12]].concat(), &[9; 28])).collect();
    let list = |kind: u32, body: &[u8], count: usize| part(b"PCOB", &[&kind.to_be_bytes()[..], &[0, 0], &(count as u16).to_be_bytes(), &[255; 4]].concat(), body);
    whole(&[named(path), part(b"PVBR", &[0; 4], &[5; 64]), grid, part(b"PWAV", &[0, 0, 0, 40, 0, 1, 0, 0], &[3; 40]), list(1, &cues, slots.len()), list(0, &[], 0)])
}

pub fn ext(path: &str, slots: &[u32]) -> Vec<u8> {
    let cues: Vec<u8> = slots.iter().flat_map(|slot| part(b"PCP2", &slot.to_be_bytes(), &[4; 40])).collect();
    let list = |kind: u32, body: &[u8], count: usize| part(b"PCO2", &[&kind.to_be_bytes()[..], &(count as u16).to_be_bytes(), &[0, 0]].concat(), body);
    whole(&[named(path), part(b"PWV3", &[0; 12], &[8; 60]), list(1, &cues, slots.len()), list(0, &[], 0), part(b"PQT2", &[0; 44], &[6; 16])])
}

fn typed(table: &(&str, &'static str, bool)) -> String {
    let cols: Vec<String> = layout::all(table)
        .iter()
        .map(|name| match *name {
            "ID" => "ID VARCHAR(255) PRIMARY KEY".into(),
            "rb_local_deleted" => "rb_local_deleted TINYINT(1) DEFAULT 0".into(),
            name if WHOLE.split(' ').any(|own| own == name) => format!("\"{name}\" INTEGER"),
            "created_at" | "updated_at" => format!("\"{name}\" DATETIME"),
            _ => format!("\"{name}\" VARCHAR(255)"),
        })
        .collect();
    format!("create table \"{}\" ({})", table.0, cols.join(","))
}

impl Rig {
    pub fn new() -> Rig {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Rig::at(place::real(&std::env::temp_dir()).join(format!("nu-rig-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
    }
    pub fn at(root: PathBuf) -> Rig {
        place::stand_in();
        let _ = fs::remove_dir_all(&root);
        for name in ["library/share", "backups", "music", "made", "data"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let rig = Rig { root };
        let con = db::made(&rig.library().join("master.db")).unwrap();
        con.execute_batch("begin").unwrap();
        for table in layout::KNOWN.iter().chain(layout::READ) {
            con.execute_batch(&typed(table)).unwrap();
        }
        con.execute_batch("insert into djmdProperty (DBID, DBVersion) values ('4711', '6000'); insert into agentRegistry (registry_id, int_1) values ('localUpdateCount', 1000); insert into djmdDevice (ID, MasterDBID, Name) values ('device', '4711', 'Mac'); insert into djmdKey (ID, ScaleName) values ('7', 'Am'); insert into djmdColor (ID, Commnt, SortKey) values ('1', 'Pink', 1); commit").unwrap();
        drop(con);
        fs::write(rig.library().join(TREE), "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<MASTER_PLAYLIST Version=\"3.0.0\" AutomaticSync=\"0\">\n    <PRODUCT Name=\"rekordbox\" Version=\"7\"/>\n    <PLAYLISTS>\n    </PLAYLISTS>\n</MASTER_PLAYLIST>").unwrap();
        rig
    }
    pub fn library(&self) -> PathBuf {
        self.root.join("library")
    }
    pub fn share(&self, path: &str) -> PathBuf {
        self.library().join("share").join(path.trim_start_matches('/'))
    }
    pub fn music(&self, id: &str, end: &str) -> String {
        self.root.join("music").join(format!("song {id}.{end}")).to_string_lossy().into_owned()
    }
    pub fn con(&self) -> Connection {
        db::open(&self.library().join("master.db")).unwrap()
    }
    pub fn run(&self, sql: &str) {
        self.con().execute_batch(sql).unwrap();
    }
    pub fn rows(&self, sql: &str) -> Vec<Row> {
        db::rows(&self.con(), sql, &[]).unwrap()
    }
    pub fn one(&self, sql: &str) -> String {
        db::one(&self.con(), sql, &[]).unwrap().text()
    }
    pub fn put(&self, table: &str, cols: &[(&str, Val)]) {
        let names: Vec<&str> = cols.iter().map(|c| c.0).collect();
        let args: Vec<&dyn rusqlite::ToSql> = cols.iter().map(|c| &c.1 as &dyn rusqlite::ToSql).collect();
        self.con().execute(&format!("insert into {table} ({}) values ({})", names.join(","), vec!["?"; names.len()].join(",")), args.as_slice()).unwrap();
    }
    pub fn bare(&self, id: &str, end: &str) {
        let path = self.music(id, end);
        fs::write(&path, format!("audio of {id}")).unwrap();
        let kind = match end {
            "flac" => 5,
            "mp3" => 1,
            _ => 12,
        };
        self.put("djmdContent", &[
            ("ID", id.into()), ("UUID", uuid(id).into()), ("FolderPath", path.into()), ("FileNameL", format!("song {id}.{end}").into()), ("Title", format!("Song {id}").into()), ("Length", 200.into()),
            ("BPM", 12800.into()), ("FileType", kind.into()), ("FileSize", 5.into()), ("Rating", 0.into()), ("Analysed", 0.into()), ("ContentLink", 0.into()), ("CueUpdated", "0".into()), ("AnalysisUpdated", "0".into()),
            ("rb_local_deleted", 0.into()), ("rb_local_usn", 10.into()), ("created_at", WHEN.into()), ("updated_at", WHEN.into()),
        ]);
    }
    pub fn song(&self, id: &str, end: &str) {
        self.bare(id, end);
        let path = rel(id);
        let files = [(path.clone(), dat("?/a", &grid(100, 400), &[])), (path.replace(".DAT", ".EXT"), ext("?/a", &[]))];
        for (n, (path, data)) in files.iter().enumerate() {
            fs::create_dir_all(self.share(path).parent().unwrap()).unwrap();
            fs::write(self.share(path), data).unwrap();
            self.put("contentFile", &[
                ("ID", format!("{id}-{n}").into()), ("ContentID", id.into()), ("Path", path.into()), ("Hash", hash::md5(data).into()), ("Size", Val::Int(data.len() as i64)),
                ("rb_local_path", format!("{}{path}", self.library().join("share").display()).into()), ("rb_local_deleted", 0.into()), ("rb_local_usn", 10.into()), ("created_at", WHEN.into()), ("updated_at", WHEN.into()),
            ]);
        }
        self.run(&format!("update djmdContent set AnalysisDataPath='{path}', Analysed=105, ContentLink=787982 where ID='{id}'"));
    }
    pub fn cue(&self, song: &str, id: &str, kind: i64, ms: i64, more: &[(&str, Val)]) {
        let mut cols: Vec<(&str, Val)> = vec![
            ("ID", id.into()), ("ContentID", song.into()), ("ContentUUID", uuid(song).into()), ("InMsec", ms.into()), ("InFrame", ((ms * 150).div_euclid(1000)).into()), ("InMpegFrame", 0.into()), ("InMpegAbs", 0.into()), ("OutMsec", (-1).into()),
            ("OutFrame", 0.into()), ("OutMpegFrame", 0.into()), ("OutMpegAbs", 0.into()), ("Kind", kind.into()), ("Color", if kind == 0 { 255 } else { -1 }.into()), ("ColorTableIndex", 0.into()), ("UUID", uuid(id).into()),
            ("rb_local_deleted", 0.into()), ("created_at", WHEN.into()), ("updated_at", WHEN.into()),
        ];
        for (name, v) in more {
            cols.retain(|c| c.0 != *name);
            cols.push((name, v.clone()));
        }
        self.put("djmdCue", &cols);
        self.mirror(song);
    }
    pub fn mirror(&self, song: &str) {
        let rows = self.rows(&format!("select * from djmdCue where ContentID='{song}' and rb_local_deleted=0 order by InMsec"));
        let all: Vec<Value> = rows.iter().map(|row| Value::Object(crate::cues::copied(row))).collect();
        self.run(&format!("delete from contentCue where ContentID='{song}'"));
        self.put("contentCue", &[("ID", uuid(song).into()), ("ContentID", song.into()), ("rb_cue_count", Val::Int(all.len() as i64)), ("Cues", Value::from(all).to_string().into()), ("rb_local_deleted", 0.into()), ("created_at", WHEN.into()), ("updated_at", WHEN.into())]);
    }
    pub fn made(&self, id: &str, from: u32) -> String {
        let folder = self.root.join("made").join(uuid(id));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ANLZ0000.DAT");
        fs::write(&path, dat("?/a", &grid(from, 400), &[])).unwrap();
        fs::write(path.with_extension("EXT"), ext("?/a", &[])).unwrap();
        fs::write(path.with_extension("2EX"), whole(&[named("?/a"), part(b"PWV7", &[0; 12], &[2; 30])])).unwrap();
        path.to_string_lossy().into_owned()
    }
    pub fn track(&self, id: &str, write: Value) -> Value {
        let row = self.rows(&format!("select FolderPath, UUID, AnalysisDataPath from djmdContent where ID='{id}'")).remove(0);
        let anlz = row.vals[2].text();
        let anlz = if anlz.is_empty() { anlz } else { self.share(&anlz).to_string_lossy().into_owned() };
        let names: Map<String, Value> = write.as_object().cloned().unwrap_or_default();
        let mut groups: Vec<&str> = vec![];
        for key in names.keys() {
            let group = if ["beats", "bpm", "cues"].contains(&key.as_str()) { "cues" } else { key.as_str() };
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        json!({"id": id, "uuid": row.vals[1].text(), "path": row.vals[0].text(), "anlz": anlz, "groups": groups, "careful": false, "write": write})
    }
    pub fn send(&self, mut plan: Value) -> (Res<()>, Vec<Value>) {
        for (key, v) in [("schema", json!(1)), ("tracks", json!([])), ("lists", json!([]))] {
            if plan.get(key).is_none() {
                plan[key] = v;
            }
        }
        let path = self.root.join("plan.json");
        fs::write(&path, plan.to_string()).unwrap();
        HEARD.with_borrow_mut(Vec::clear);
        let done = tracks::write(&path, &self.library(), Some(&self.root.join("backups")));
        (done, HEARD.with_borrow_mut(std::mem::take))
    }
    pub fn sent(&self, plan: Value) -> Value {
        let (done, heard) = self.send(plan);
        assert_eq!(done, Ok(()), "{heard:?}");
        heard.into_iter().rev().find(|event| event["event"] == "done").unwrap()
    }
    pub fn back(&self) {
        tracks::restore(&self.library(), Some(&self.root.join("backups"))).unwrap();
    }
    pub fn files(&self) -> Vec<(String, String)> {
        fn walk(folder: &Path, out: &mut Vec<(String, String)>) {
            for item in fs::read_dir(folder).into_iter().flatten().flatten() {
                if item.path().is_dir() {
                    walk(&item.path(), out);
                } else {
                    out.push((item.path().to_string_lossy().into_owned(), hash::sha256_file(&item.path()).unwrap()));
                }
            }
        }
        let mut out = vec![];
        walk(&self.library().join("share"), &mut out);
        out.push((TREE.into(), hash::sha256_file(&self.library().join(TREE)).unwrap()));
        out.sort();
        out
    }
    pub fn state(&self) -> (String, Vec<(String, String)>) {
        (guard::fingerprint(&self.library()).unwrap(), self.files())
    }
    pub fn saved(&self) -> usize {
        crate::backup::named(&self.root.join("backups")).len()
    }
    pub fn read(&self, folder: &str) -> Value {
        let out = self.root.join(folder).join("catalog.json");
        assert!(matches!(snapshot::run(&self.library(), &out), Ok(snapshot::End::Done)));
        serde_json::from_slice(&fs::read(out).unwrap()).unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn why<'v>(done: &'v Value, id: &str) -> Vec<(&'v str, String)> {
    done.list("skipped").iter().filter(|row| row.text("id") == id).map(|row| (row.text("reason"), row["groups"].to_string())).collect()
}
