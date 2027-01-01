//! One-way staging, with optional publication to a confirmed blank drive.
//! The master library and original media remain untouched.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufRead, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use ::stick::{
    files::{self, Phase, Step, Watch},
    fresh::{self, Item},
    hand::{self, Room, Who},
    model::{Fault, Look, Slot},
    work::each,
};

mod audio;
mod bond;
mod both;
mod browse;
mod carry;
mod choice;
mod device;
mod finger;
mod format;
mod grip;
mod history;
mod journal;
mod judge;
mod known;
mod ledger;
mod lists;
mod look;
mod loops;
mod memory;
mod mend;
mod mirror;
mod names;
mod owned;
mod plan;
mod player;
mod pool;
mod preflight;
mod returns;
mod scan;
mod progress;
mod proof;
mod seen;
mod stage;
mod stick;
mod swap;
mod tapes;
mod together;
mod trail;
mod turn;
#[cfg(test)]
mod trial;
mod twin;
#[cfg(test)]
mod nametrial;
mod update;
mod whole;
mod verify;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn private_folder(parent: &Path, prefix: &str) -> io::Result<Room> {
    Room::new(parent, prefix)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    destination: PathBuf,
    usb_identity: Option<String>,
    playlist: Option<String>,
    lists: Option<Vec<lists::Shelf>>,
    device_name: Option<String>,
    categories: Option<Vec<String>>,
    sorts: Option<Vec<String>>,
    sub_column: Option<String>,
    tracks: Vec<audio::Track>,
    display: Option<player::Screen>,
    #[serde(default)]
    player_files: BTreeMap<String, String>,
    profile: Option<PathBuf>,
    #[serde(default)]
    background: u8,
    #[serde(default)]
    color_names: Vec<String>,
    #[serde(default)]
    convert: bool,
    #[serde(default)]
    edited: BTreeSet<String>,
    #[serde(default)]
    library: update::Library,
}

impl Request {
    fn mark(mut self) -> Self {
        for track in &mut self.tracks {
            track.edited = track.content_id().is_ok_and(|id| self.edited.contains(&id.to_string()));
        }
        self
    }
    fn tag(&mut self) -> Option<update::Known> {
        let known = self.library.read()?;
        for track in &mut self.tracks {
            if let (None, Ok(id)) = (&track.my_tags, track.content_id()) {
                track.my_tags = known.linked.get(&id.to_string()).cloned();
            }
        }
        Some(known)
    }
}

const LIMIT: u64 = 32 * 1024 * 1024;
const CLUSTER: u64 = 128 * 1024;

fn scratch() -> Result<PathBuf> {
    let folder = std::env::temp_dir().canonicalize()?;
    if folder.starts_with("/Volumes") {
        return Err("Use temporary storage on this Mac".into());
    }
    Ok(folder)
}

fn check(req: &Request) -> Result<Value> {
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get() / 2)
        .clamp(1, 6);
    let size = req.tracks.len().div_ceil(workers).max(1);
    let checked = std::thread::scope(|scope| {
        let jobs = req
            .tracks
            .chunks(size)
            .map(|part| scope.spawn(|| part.iter().map(audio::Track::check).collect::<Vec<_>>()))
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|job| job.join().map_err(|_| "Could not check every track"))
            .collect::<std::result::Result<Vec<_>, _>>()
    })?;
    let mut problems = BTreeMap::<&str, Vec<Value>>::new();
    let mut seen = BTreeSet::new();
    let mut bytes = 8 * 1024 * 1024;
    for (track, mut found) in req.tracks.iter().zip(checked.into_iter().flatten()) {
        let id = track.content_id()?.to_string();
        if let Ok((device, file, ..)) = audio::stamp(&track.path) {
            if !seen.insert((device, file)) && found.problem.is_none() {
                found.problem = Some(("duplicate", "The same file is used twice".into()));
            }
        }
        bytes += found.bytes.div_ceil(CLUSTER) * CLUSTER + track.companions();
        let mut add = |kind, note: &str| {
            problems
                .entry(kind)
                .or_default()
                .push(json!({"id":id,"note":note}));
        };
        if let Some((kind, note)) = &found.problem {
            add(kind, note);
            continue;
        }
        if found.limited {
            add("limited", "");
        }
        if found.bare {
            add("bare", "");
        }
    }
    Ok(json!({"bytes":bytes,"problems":problems}))
}

fn order(slots: &mut [Slot], requested: Option<Vec<String>>) -> Result<()> {
    let Some(names) = requested else { return Ok(()) };
    if names.is_empty() {
        return Err("Keep at least one active menu item".into());
    }
    for s in slots.iter_mut() {
        s.shown = false;
        s.order = 0;
    }
    for (pos, name) in names.iter().enumerate() {
        let s = slot(slots, name).ok_or_else(|| format!("Unknown menu item {name}"))?;
        if s.shown {
            return Err(format!("Duplicate menu item {name}").into());
        }
        s.shown = true;
        s.order = u16::try_from(pos + 1)?;
    }
    Ok(())
}

fn slot<'a>(slots: &'a mut [Slot], name: &str) -> Option<&'a mut Slot> {
    slots.iter_mut().find(|s| ::stick::look::name(s.item).is_some_and(|known| known.eq_ignore_ascii_case(name.trim())))
}

fn text_check(name: &str) -> Result<()> {
    if name.trim().is_empty()
        || name.chars().any(char::is_control)
        || name.encode_utf16().count() > 128
    {
        return Err("Specify a name of 1–128 characters with no control characters".into());
    }
    Ok(())
}

fn empty_local_folder(path: &Path) -> Result<(PathBuf, u64, u64)> {
    if !path.is_absolute() || !fs::symlink_metadata(path)?.is_dir() {
        return Err("Choose an existing, empty local folder".into());
    }
    let root = path.canonicalize()?;
    let meta = fs::metadata(&root)?;
    let parent = root
        .parent()
        .ok_or("The volume root cannot be a staging folder")?;
    if root.starts_with("/Volumes")
        || fs::metadata(parent)?.dev() != meta.dev()
        || meta.dev() != fs::metadata(std::env::current_exe()?)?.dev()
    {
        return Err("Use a local staging folder on the same disk as Studio. Device roots and external volumes are excluded".into());
    }
    if fs::read_dir(&root)?.next().is_some() {
        return Err("Choose an empty folder. Existing exports cannot be changed".into());
    }
    Ok((root, meta.dev(), meta.ino()))
}

fn sealed(folder: &Path) -> Result<fs::File> {
    let folder = fs::File::open(folder)?;
    stick::seal(&folder, true)?;
    Ok(folder)
}

struct Told {
    progress: Mutex<progress::Progress>,
    titles: Vec<String>,
    sizes: Vec<u64>,
    turns: Vec<bool>,
    done: Mutex<Vec<f64>>,
    ready: AtomicUsize,
    from: f64,
    to: f64,
}

impl Told {
    fn say(&self, stage: &'static str, done: usize, title: &str, part: f64) {
        self.progress.lock().unwrap_or_else(|held| held.into_inner()).send(stage, done, self.titles.len(), title, part);
    }

    fn prepared(&self, song: usize) {
        let done = self.ready.fetch_add(1, Ordering::Relaxed) + 1;
        if done == self.titles.len() {
            return;
        }
        self.say("preparing", done, &self.titles[song], self.from * done as f64 / self.titles.len() as f64);
    }
}

impl Watch for Told {
    fn stopped(&self) -> bool {
        progress::canceled()
    }

    fn step(&self, step: Step) {
        if !matches!(step.phase, Phase::Copying | Phase::Converting) {
            return;
        }
        let mut done = self.done.lock().unwrap_or_else(|held| held.into_inner());
        done[step.song] = (step.done as f64 / step.total.max(1) as f64).min(1.);
        let whole = self.sizes.iter().sum::<u64>().max(1) as f64;
        let brought = done.iter().zip(&self.sizes).map(|(part, size)| part * *size as f64).sum::<f64>();
        let finished = done.iter().filter(|part| **part >= 1.).count();
        let turning = done.iter().zip(&self.turns).any(|(part, turns)| *turns && *part < 1.);
        let stage = if turning { "converting" } else { "copying" };
        self.say(stage, finished, &self.titles[step.song], self.from + (self.to - self.from) * brought / whole);
    }
}

fn stopped(fault: Fault) -> Box<dyn std::error::Error> {
    progress::check().err().unwrap_or_else(|| fault.into())
}

fn export(req: Request, live: bool) -> Result<Value> {
    let mut req = req.mark();
    let known = req.tag();
    let destination = req.destination.clone();
    let mut removable = None;
    let _reserved;
    if let Some(expected) = req.usb_identity.as_deref() {
        let device = device::Device::open(&destination, Some(expected))?;
        stick::seal(&device.root, true)?;
        device.probe()?;
        _reserved = private_folder(&scratch()?, "nu-crate-empty-")?;
        req.destination = _reserved.path().to_owned();
        removable = Some(device);
    }
    let checked = empty_local_folder(&req.destination)?;
    let dest = &checked.0;
    let _sealed = if removable.is_none() { Some(sealed(dest)?) } else { None };
    let parent = dest.parent().ok_or("Missing parent folder")?;
    if req.tracks.is_empty() {
        return Err("No tracks selected".into());
    }
    let count = req.tracks.len();
    let lists = lists::select(req.playlist, req.lists, &req.tracks)?;
    let mut look = Look { name: req.device_name.unwrap_or_else(|| "NU CRATE".into()), ..Default::default() };
    text_check(&look.name)?;
    order(&mut look.menus, req.categories)?;
    order(&mut look.sorts, req.sorts)?;
    if let Some(column) = req.sub_column.filter(|x| !x.is_empty()) {
        look.column = Some(slot(&mut look.sorts, &column).ok_or("Unsupported sub-column")?.item);
    }
    let mut extras = player::files(req.display.as_ref(), &req.player_files)?;
    extras.extend(player::profile(req.profile.as_deref()));
    player::names(&mut look.colors, &req.color_names)?;
    if req.background > 8 {
        return Err("Unknown background color".into());
    }
    look.background = req.background;
    let (prepared, copied, verified) = if removable.is_some() {
        (0.05, 0.35, 0.4)
    } else {
        (0.1, 0.9, 1.)
    };
    let stage = private_folder(parent, ".nu-studio-stage-")?;
    let mut ids = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let stamps = req.tracks.iter().map(|t| {
        let signature = audio::stamp(&t.path)?;
        if !seen.insert((signature.0, signature.1)) || !ids.insert(t.content_id()?) {
            return Err(format!("Duplicate file or content ID at {}", t.title).into());
        }
        Ok(signature)
    });
    let stamps = stamps.map(|stamp: Result<audio::Stamp>| stamp.map_err(|e| e.to_string())).collect::<Vec<_>>();
    let mut told = Told {
        progress: Mutex::new(progress::Progress::new(live)),
        titles: req.tracks.iter().map(|t| t.title.clone()).collect(),
        sizes: vec![0; count],
        turns: vec![],
        done: Mutex::new(vec![0.; count]),
        ready: AtomicUsize::new(0),
        from: prepared,
        to: copied,
    };
    told.say("preparing", 0, &told.titles[0], 0.);
    let songs = each(count, &told, &|i, _| {
        let t = &req.tracks[i];
        stamps[i].as_ref().map_err(|e| Fault::Refused(e.clone()))?;
        let song = t.ready(true).map_err(|e| Fault::Refused(format!("{} — {e}", t.title)))?;
        told.prepared(i);
        Ok(Arc::new(song))
    })
    .map_err(stopped)?;
    let stamps = stamps.into_iter().collect::<std::result::Result<Vec<_>, _>>()?;
    let turned = |i: usize| req.convert && !songs[i].plays;
    let home = fs::metadata(stage.path())?.dev();
    let whole = stamps.iter().map(|s| s.2).sum::<u64>().max(1);
    let cloned = stamps.iter().enumerate().filter(|(i, s)| s.0 == home && !turned(*i)).map(|(_, s)| s.2).sum::<u64>();
    let (copied, verified) = if removable.is_some() {
        let copied = prepared + (copied - prepared) * (1. - cloned as f64 / whole as f64);
        (copied, copied + 0.05)
    } else {
        (copied, verified)
    };
    told.sizes = stamps.iter().map(|s| s.2).collect();
    told.turns = (0..count).map(turned).collect();
    told.to = copied;
    let items = songs.iter().zip(&req.tracks).enumerate().map(|(i, (ready, track))| Item {
        song: ready.song.clone(),
        from: track.path.clone(),
        cover: ready.cover.clone(),
        turn: turned(i).then_some(ready.aim),
    });
    let whole = fresh::Order {
        items: items.collect(),
        lists: lists.clone(),
        tags: known.as_ref().map_or_else(Vec::new, |known| known.tags.clone()),
        look: look.clone(),
        owner: known.as_ref().map_or(0, |known| u32::try_from(known.db).unwrap_or(0)),
        files: extras.clone(),
        day: files::today(),
        settled: removable.is_none(),
    };
    let sheets = |i: usize| songs[i].trio().map_err(|e| Fault::Refused(e.to_string()))?.ok_or_else(|| Fault::Refused("Missing grid source".into()));
    let made = fresh::make(stage.path(), whole, &sheets, &told).map_err(stopped)?;
    let mut progress = told.progress.into_inner().unwrap_or_else(|held| held.into_inner());
    progress.send("verifying", 0, count, "", copied);
    let audio = verify::check(stage.path(), &songs, &lists, &look, &mut |i| {
        progress::check()?;
        progress.send(
            "verifying",
            i,
            count,
            "",
            copied + (verified - copied) * i as f64 / count as f64,
        );
        Ok(())
    })?;
    if audio.len() != count {
        return Err("Incomplete staging. Audio is missing".into());
    }
    player::verify(stage.path(), &extras)?;
    for (t, previous) in req.tracks.iter().zip(stamps) {
        if audio::stamp(&t.path)? != previous {
            return Err(format!("Source changed during export — {}", t.title).into());
        }
    }
    if empty_local_folder(&req.destination)? != checked {
        return Err("Destination changed during export".into());
    }
    progress::check()?;
    // A same-filesystem directory rename is atomic. POSIX refuses replacement
    // if the folder has acquired even one entry during the last check.
    if let Some(device) = removable {
        device.publish(stage.path(), &mut |done, total| {
            let part = (done as f64 / total as f64).min(1.);
            progress.send("writing", 0, 0, "", verified + (1. - verified) * part);
            progress::check()
        })?;
    } else {
        hand::land_folder(Who::Export, stage.path(), dest, &hand::look(dest)?)?;
        stage.forget();
        files::settle_folder(parent)?;
        let _ = trail::folder(dest);
    }
    Ok(
        json!({"tracks":count,"playlists":lists.iter().filter(|p|!p.folder).count(),"destination":destination,"verified":true,"databases":["export.pdb","exportLibrary.db"],"bytes":made.bytes,"analysisFiles":made.sheets}),
    )
}

fn request<T: serde::de::DeserializeOwned>(input: impl Read) -> Result<T> {
    let mut bytes = vec![];
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Export request exceeds 32 MiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn one<T: serde::de::DeserializeOwned>() -> Result<T> {
    let input = io::stdin().lock().take(LIMIT);
    Ok(serde_json::Deserializer::from_reader(input).into_iter().next().ok_or("Missing order")??)
}

fn line<T: serde::de::DeserializeOwned>() -> Result<T> {
    let mut line = vec![];
    io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_until(b'\n', &mut line)?;
    request(line.as_slice())
}

fn listen() {
    std::thread::spawn(|| {
        let _ = io::stdin().lock().read(&mut [0]);
        progress::cancel();
    });
}

fn live<T: serde::de::DeserializeOwned>() -> Result<T> {
    let job = line()?;
    listen();
    Ok(job)
}

fn recordings(order: tapes::Order) -> Value {
    if order.go {
        listen();
    }
    update::renamed(tapes::run(&order, true))
}

fn watched() -> Result<Value> {
    export(live()?, true)
}

fn formatted() -> Result<Value> {
    let order = live()?;
    let mut say = |stage: &str| println!("{}", json!({"stage":stage}));
    Ok(format::format(&order, &mut say).unwrap_or_else(|stop| stop.report()))
}

fn run() -> Result<Value> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd, path] if cmd == "--list" => browse::list(Path::new(path)),
        [cmd, path] if cmd == "--history" => history::read(Path::new(path)),
        [cmd, path] if cmd == "--probe" => device::Device::open(Path::new(path), None)?.probe(),
        [cmd, path] if cmd == "--settings" => player::read(Path::new(path)),
        [cmd] if cmd == "--check" => check(&request::<Request>(io::stdin().lock())?.mark()),
        [cmd] if cmd == "--check-usb" => Ok(update::reply(live().and_then(preflight::run))),
        [cmd] if cmd == "--drives" => format::drives(),
        [cmd] if cmd == "--drive" => format::describe(&request(io::stdin().lock())?),
        [cmd] if cmd == "--format" => formatted(),
        [cmd] if cmd == "--stick" => choice::visit(request(io::stdin().lock())?),
        [cmd] if cmd == "--choose" => choice::save(request(io::stdin().lock())?).map(update::renamed),
        [cmd] if cmd == "--remember" => update::remember(request(io::stdin().lock())?).map(update::renamed),
        [cmd] if cmd == "--recover" => update::mend(&request(io::stdin().lock())?).map(update::renamed),
        [cmd] if cmd == "--preview" => Ok(update::reply(live().and_then(|order| update::run(order, true, false)))),
        [cmd] if cmd == "--update" => Ok(update::reply(live().and_then(|order| update::run(order, true, true)))),
        [cmd] if cmd == "--returns" => Ok(update::reply(one().and_then(|order| returns::scan(&order)))),
        [cmd] if cmd == "--returned" => Ok(update::reply(one().and_then(|order| returns::handled(&order)))),
        [cmd] if cmd == "--tapes" => Ok(line().map_or_else(|error| update::reply(Err(error)), recordings)),
        [cmd] if cmd == "--together" => Ok(live().and_then(together::told).unwrap_or_else(|error| update::reply(Err(error)))),
        [cmd] if cmd == "--turn" => turn::run(&request(io::stdin().lock())?),
        [cmd] if cmd == "--scan" => scan::run(&request(io::stdin().lock())?),
        [cmd] if cmd == "--watch" => Ok(watched().unwrap_or_else(|e| {
            json!({"error":e.to_string(),"canceled":progress::canceled(),
                "partial":e.is::<progress::Partial>()})
        })),
        [] => export(request(io::stdin().lock())?, false),
        _ => Err("Usage: nu-studio-export [--check | --check-usb | --watch | --preview | --update | --together | --returns | --returned | --tapes | --recover | --drives | --drive | --format | --list FOLDER | --history FOLDER | --settings FOLDER | --probe /Volumes/USB]".into()),
    }
}

fn main() {
    match run() {
        Ok(value) => println!("{value}"),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}
