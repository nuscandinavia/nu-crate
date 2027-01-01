use crate::model::{refuse, Result};
use rusqlite::Connection;
use std::collections::BTreeSet;

pub const TABLES: [&str; 22] = [
    "album(album_id integer primary key, name varchar, artist_id integer, image_id integer, isComplation integer, nameForSearch varchar)",
    "artist(artist_id integer primary key, name varchar, nameForSearch varchar)",
    "category(category_id integer primary key, menuItem_id integer, sequenceNo integer, isVisible integer)",
    "color(color_id integer primary key, name varchar)",
    "content(content_id integer primary key, title varchar, titleForSearch varchar, subtitle varchar, bpmx100 integer, length integer, trackNo integer, discNo integer, artist_id_artist integer, artist_id_remixer integer, artist_id_originalArtist integer, artist_id_composer integer, artist_id_lyricist integer, album_id integer, genre_id integer, label_id integer, key_id integer, color_id integer, image_id integer, djComment varchar, rating integer, releaseYear integer, releaseDate varchar, dateCreated varchar, dateAdded varchar, path varchar, fileName varchar, fileSize integer, fileType integer, bitrate integer, bitDepth integer, samplingRate integer, isrc varchar, djPlayCount integer, isHotCueAutoLoadOn integer, isKuvoDeliverStatusOn integer, kuvoDeliveryComment varchar, masterDbId integer, masterContentId integer, analysisDataFilePath varchar, analysedBits integer, contentLink integer, hasModified integer, cueUpdateCount integer, analysisDataUpdateCount integer, informationUpdateCount integer)",
    "cue(cue_id integer primary key, content_id integer, kind integer, colorTableIndex integer, cueComment varchar, isActiveLoop integer, beatLoopNumerator integer, beatLoopDenominator integer, inUsec integer, outUsec integer, in150FramePerSec integer, out150FramePerSec integer, inMpegFrameNumber integer, outMpegFrameNumber integer, inMpegAbs integer, outMpegAbs integer, inDecodingStartFramePosition integer, outDecodingStartFramePosition integer, inFileOffsetInBlock integer, OutFileOffsetInBlock integer, inNumberOfSampleInBlock integer, outNumberOfSampleInBlock integer)",
    "genre(genre_id integer primary key, name varchar)",
    "history(history_id integer primary key, sequenceNo integer, name varchar, attribute integer, history_id_parent integer)",
    "history_content(history_id integer, content_id integer, sequenceNo integer)",
    "hotCueBankList(hotCueBankList_id integer primary key, sequenceNo integer, name varchar, image_id integer, attribute integer, hotCueBankList_id_parent integer)",
    "hotCueBankList_cue(hotCueBankList_id integer, cue_id integer, sequenceNo integer)",
    "image(image_id integer primary key, path varchar)",
    "key(key_id integer primary key, name varchar)",
    "label(label_id integer primary key, name varchar)",
    "menuItem(menuItem_id integer primary key, kind integer, name varchar)",
    "myTag(myTag_id integer primary key, sequenceNo integer, name varchar, attribute integer, myTag_id_parent integer)",
    "myTag_content(myTag_id integer, content_id integer)",
    "playlist(playlist_id integer primary key, sequenceNo integer, name varchar, image_id integer, attribute integer, playlist_id_parent integer)",
    "playlist_content(playlist_id integer, content_id integer, sequenceNo integer)",
    "property(deviceName varchar, dbVersion varchar, numberOfContents integer, createdDate varchar, backGroundColorType integer, myTagMasterDBID integer)",
    "recommendedLike(content_id_1 integer, content_id_2 integer, rating integer, createdDate integer)",
    "sort(sort_id integer primary key, menuItem_id integer, sequenceNo integer, isVisible integer, isSelectedAsSubColumn integer)",
];

const SEVEN: &str = "property(deviceName varchar, dbVersion varchar, numberOfContents integer, createdDate varchar, backGroundColorType integer, myTagMasterDBID integer, appName varchar, appVersion varchar)";

pub fn create(db: &Connection, seven: bool) -> Result<()> {
    for table in TABLES {
        let table = if seven && table.starts_with("property(") { SEVEN } else { table };
        db.execute_batch(&format!("CREATE TABLE {table}"))?;
    }
    Ok(())
}

type Shape = BTreeSet<(String, String, bool)>;

fn wanted(table: &str) -> (&str, Shape) {
    let (name, columns) = table.split_once('(').unwrap_or((table, ""));
    let column = |text: &str| {
        let mut words = text.trim().split(' ');
        let (name, kind) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        (name.to_owned(), kind.to_owned(), words.next().is_some())
    };
    (name, columns.trim_end_matches(')').split(',').map(column).collect())
}

pub fn list(table: &str) -> Vec<String> {
    let table = TABLES.iter().map(|text| wanted_in_order(text)).find(|(name, _)| *name == table);
    table.map(|(_, columns)| columns).unwrap_or_default()
}

fn wanted_in_order(table: &str) -> (&str, Vec<String>) {
    let (name, columns) = table.split_once('(').unwrap_or((table, ""));
    (name, columns.split(',').filter_map(|column| column.trim().split([' ', ')']).next()).map(str::to_owned).collect())
}

pub fn columns(db: &Connection, table: &str) -> Result<BTreeSet<String>> {
    let mut query = db.prepare_cached("SELECT name FROM pragma_table_info(?1)")?;
    let names = query.query_map([table], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

pub fn known(db: &Connection) -> Result<()> {
    const STRANGE: &str = "This USB holds a newer kind of library that NU CRATE does not know yet. Nothing was changed";
    if db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok" {
        return refuse("The library on this USB is damaged. Nothing was changed");
    }
    let mut query = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'")?;
    let there = query.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
    if there.len() != TABLES.len() {
        return refuse(STRANGE);
    }
    let mut query = db.prepare("SELECT name,lower(type),pk>0 FROM pragma_table_info(?1)")?;
    for table in TABLES {
        let (name, shape) = wanted(table);
        let found = query.query_map([name], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<Shape>>()?;
        if found != shape && !(name == "property" && found == wanted(SEVEN).1) {
            return refuse(STRANGE);
        }
    }
    let version: Option<String> = db.query_row("SELECT (SELECT dbVersion FROM property LIMIT 1)", [], |row| row.get(0))?;
    if version.is_some_and(|version| version == "10000" || version == "1000") { Ok(()) } else { refuse(STRANGE) }
}
