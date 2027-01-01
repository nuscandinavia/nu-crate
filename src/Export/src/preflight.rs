use crate::{
    lists, look::{self, Held}, private_folder, progress::{self, Progress}, scratch, stick::Stick,
    swap, Result,
};
use ::stick::{anlz::File as Analysis, model::Song};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Read, os::unix::fs::FileExt, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    destination: PathBuf,
    key: Option<String>,
}

#[derive(Default)]
struct Findings {
    total: usize,
    examples: Vec<String>,
}

impl Findings {
    fn add(&mut self, label: &str, detail: &str) {
        self.total += 1;
        if self.examples.len() < 100 {
            let line = format!("{label} — {detail}");
            self.examples.push(line.chars().take(400).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
}

fn music(stick: &Stick, song: &Song) -> Result<()> {
    let file = stick.open_file(&song.path)?.ok_or("Missing audio file")?;
    let len = file.metadata()?.len();
    if len == 0 {
        return Err("Empty audio file".into());
    }
    if song.size > 0 && len != u64::from(song.size) {
        return Err("Audio size differs from the library".into());
    }
    let mut bytes = [0; 4096];
    let count = len.min(bytes.len() as u64);
    for at in [0, len - count] {
        file.read_exact_at(&mut bytes[..count as usize], at)?;
    }
    Ok(())
}

fn analysis(stick: &Stick, song: &Song) -> Result<()> {
    if song.analysis.is_empty() {
        return Err("No analysis linked".into());
    }
    let data = stick.read(&song.analysis, 64 * 1024 * 1024)?.ok_or("Missing analysis file")?;
    let dat = Analysis::read(&data)?;
    if dat.path().is_none_or(|path| look::fold(&path) != look::fold(&song.path)) {
        return Err("Analysis does not point to this audio".into());
    }
    if dat.part(b"PWAV").is_none_or(|wave| wave.is_empty()) {
        return Err("No preview waveform".into());
    }
    let mut ext = stick.open_file(&look::sibling(&song.analysis, "EXT"))?.ok_or("Missing extended analysis")?;
    let mut header = [0; 12];
    ext.read_exact(&mut header)?;
    if !header.starts_with(b"PMAI") || u64::from(u32::from_be_bytes(header[8..].try_into()?)) != ext.metadata()?.len() {
        return Err("Damaged extended analysis".into());
    }
    Ok(())
}

fn steady(stick: &Stick) -> Result<()> {
    if swap::pending(stick)? {
        return Err("An update is unfinished. Reconnect the USB and let recovery finish before checking again".into());
    }
    for name in [look::WAL, "PIONEER/rekordbox/exportLibrary.db-journal"] {
        if stick.open_file(name)?.map(|f| f.metadata()).transpose()?.is_some_and(|meta| meta.len() > 0) {
            return Err("OneLibrary has pending changes. Close its writer and check again".into());
        }
    }
    Ok(())
}

pub fn run(order: Order) -> Result<Value> {
    inspect(order, &mut Progress::new(true))
}

fn inspect(order: Order, progress: &mut Progress) -> Result<Value> {
    let stick = Stick::still(&order.destination, None)?;
    if order.key.is_some_and(|key| key != stick.key) {
        return Err("The USB changed. Select it again".into());
    }
    stick.seal(false)?;
    steady(&stick)?;
    progress::check()?;
    let room = private_folder(&scratch()?, "nu-crate-check-")?;
    let held = Held::load(&stick, room.path(), &|path, error| {
        let name = if path == look::ONE { "OneLibrary" } else { "Device Library" };
        format!("Cannot read {name}. {error}")
    })?;
    if held.blank() {
        return Err("No Device Library or OneLibrary found. Export music to this USB first".into());
    }
    let mut issues = Findings::default();
    let mut songs = BTreeMap::new();
    let mut catalogs = vec![];
    for (name, library) in [("Device Library", held.old.as_ref()), ("OneLibrary", held.one.as_ref().map(|one| &one.library))] {
        let Some(library) = library else {
            issues.add(name, "Missing. Check which library your players need");
            continue;
        };
        lists::catalog(library).map_err(|error| format!("{name} playlists could not be verified. {error}"))?;
        catalogs.push(json!({"name":name,"tracks":library.songs.len(),"playlists":library.lists.iter().filter(|list| !list.folder).count()}));
        for song in &library.songs {
            songs.entry((&song.path, &song.analysis, song.size)).or_insert(song);
        }
    }
    if held.apart && catalogs.len() == 2 {
        issues.add("Libraries differ", "Check tracks and playlist order on both player types");
    }
    if songs.is_empty() {
        return Err("There are no tracks on this USB. Export music first".into());
    }
    let total = songs.len();
    for (n, song) in songs.into_values().enumerate() {
        progress::check()?;
        let title = if song.title.is_empty() { &song.path } else { &song.title };
        let label = if song.artist.is_empty() { title.clone() } else { format!("{} • {title}", song.artist) };
        let label: String = label.chars().take(160).collect();
        progress.send("checking", n, total, &label, n as f64 / total as f64);
        if let Err(error) = music(&stick, song) {
            issues.add(&label, &format!("Audio • {error}"));
        }
        if let Err(error) = analysis(&stick, song) {
            issues.add(&label, &format!("Analysis • {error}"));
        }
    }
    progress::check()?;
    steady(&stick)?;
    if look::token(&stick)? != held.token {
        return Err("The library changed during the check. Check again".into());
    }
    stick.recheck()?;
    Ok(json!({"catalogs":catalogs, "issues":issues.total, "examples":issues.examples}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::{older, walk, Shop};
    use std::{fs, os::unix::fs::symlink};

    fn check(shop: &Shop) -> Result<Value> {
        inspect(Order { destination: shop.stick.clone(), key: None }, &mut Progress::new(false))
    }

    fn library() -> Shop {
        let mut shop = Shop::new(3);
        shop.list("1", "Set", "root", &[1, 2, 3]);
        shop.sync();
        shop
    }

    #[test]
    fn checks_both_catalogs_and_preserves_every_file() {
        let shop = library();
        let before = walk(&shop.stick);
        let report = check(&shop).unwrap();
        assert_eq!(report["issues"], 0, "{report}");
        for i in 0..2 {
            assert_eq!(report["catalogs"][i]["tracks"], 3);
            assert_eq!(report["catalogs"][i]["playlists"], 1);
        }
        assert_eq!(walk(&shop.stick), before);
    }

    #[test]
    fn reports_missing_music_truncation_and_bad_analysis_together() {
        let shop = library();
        let songs = older(&shop.stick).songs;
        let file = |path: &str| shop.stick.join(path.trim_start_matches('/'));
        fs::remove_file(file(&songs[0].path)).unwrap();
        fs::write(file(&songs[1].path), b"cut").unwrap();
        fs::write(file(&songs[2].analysis), b"broken").unwrap();
        let before = walk(&shop.stick);
        let report = check(&shop).unwrap();
        assert_eq!(report["issues"], 3, "{report}");
        assert!(report.to_string().contains("Missing audio"));
        assert!(report.to_string().contains("Audio size"));
        assert!(report.to_string().contains("Analysis"));
        assert_eq!(walk(&shop.stick), before);
    }

    #[test]
    fn a_missing_library_or_link_to_the_original_is_reported() {
        let shop = library();
        let song = &older(&shop.stick).songs[0];
        let path = shop.stick.join(song.path.trim_start_matches('/'));
        fs::remove_file(&path).unwrap();
        symlink(shop.songs[&(song.content as u32)]["path"].as_str().unwrap(), path).unwrap();
        fs::remove_file(shop.stick.join(look::ONE)).unwrap();
        let report = check(&shop).unwrap();
        assert_eq!(report["issues"], 2, "{report}");
        assert!(report.to_string().contains("OneLibrary"));
    }

    #[test]
    fn no_pass_for_blank_damaged_or_unsettled_libraries() {
        assert!(check(&Shop::new(0)).is_err());
        let shop = library();
        let stage = shop.stick.join(crate::journal::STAGE);
        fs::create_dir(&stage).unwrap();
        assert!(check(&shop).unwrap_err().to_string().contains("unfinished"));
        fs::remove_dir(stage).unwrap();
        fs::write(shop.stick.join(look::WAL), b"pending").unwrap();
        assert!(check(&shop).unwrap_err().to_string().contains("pending"));
        fs::remove_file(shop.stick.join(look::WAL)).unwrap();
        fs::write(shop.stick.join(look::LEGACY), b"bad").unwrap();
        assert!(check(&shop).unwrap_err().to_string().contains("Device Library"));
    }

    #[test]
    fn checking_an_interrupted_update_never_consumes_recovery_markers() {
        let shop = library();
        let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
        let stage = shop.stick.join(crate::journal::STAGE);
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("journal.next"), b"interrupted").unwrap();
        fs::write(folder.join("open"), b"").unwrap();
        let before = (walk(&shop.stick), walk(&shop.record()));
        for _ in 0..2 {
            assert!(check(&shop).unwrap_err().to_string().contains("unfinished"));
            assert_eq!((walk(&shop.stick), walk(&shop.record())), before);
        }
    }

    #[test]
    fn rejects_a_swapped_drive_and_a_library_changed_during_the_check() {
        let shop = library();
        let order = Order { destination: shop.stick.clone(), key: Some("another".into()) };
        assert!(inspect(order, &mut Progress::new(false)).unwrap_err().to_string().contains("USB changed"));
        let path = shop.stick.join(look::LEGACY);
        progress::at("checking", Box::new(move || fs::remove_file(path).unwrap()));
        assert!(check(&shop).unwrap_err().to_string().contains("library changed"));
    }
}
