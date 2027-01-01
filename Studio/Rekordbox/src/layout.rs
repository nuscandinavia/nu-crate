use crate::db::{self, Val};
use crate::trouble::{refused, Res};
use rusqlite::Connection;

const FULL: &str = "UUID rb_data_status rb_local_data_status rb_local_deleted rb_local_synced usn rb_local_usn created_at updated_at";

pub const KNOWN: &[(&str, &str, bool)] = &[
    ("agentRegistry", "registry_id id_1 id_2 int_1 int_2 str_1 str_2 date_1 date_2 text_1 text_2 created_at updated_at", false),
    ("contentCue", "ID ContentID Cues rb_cue_count", true),
    ("contentFile", "ID ContentID Path Hash Size rb_local_path rb_insync_hash rb_insync_local_usn rb_file_hash_dirty rb_local_file_status rb_in_progress rb_process_type rb_temp_path rb_priority rb_file_size_dirty", true),
    ("djmdAlbum", "ID Name AlbumArtistID ImagePath Compilation SearchStr", true),
    ("djmdArtist", "ID Name SearchStr", true),
    ("djmdContent", "ID FolderPath FileNameL FileNameS Title ArtistID AlbumID GenreID BPM Length TrackNo BitRate BitDepth Commnt FileType Rating ReleaseYear RemixerID LabelID OrgArtistID KeyID StockDate ColorID DJPlayCount ImagePath MasterDBID MasterSongID AnalysisDataPath SearchStr FileSize DiscNo ComposerID Subtitle SampleRate DisableQuantize Analysed ReleaseDate DateCreated ContentLink Tag ModifiedByRBM HotCueAutoLoad DeliveryControl DeliveryComment CueUpdated AnalysisUpdated TrackInfoUpdated Lyricist ISRC SamplerTrackInfo SamplerPlayOffset SamplerGain VideoAssociate LyricStatus ServiceID OrgFolderPath Reserved1 Reserved2 Reserved3 Reserved4 ExtInfo rb_file_id DeviceID rb_LocalFolderPath SrcID SrcTitle SrcArtistName SrcAlbumName SrcLength", true),
    ("djmdCue", "ID ContentID InMsec InFrame InMpegFrame InMpegAbs OutMsec OutFrame OutMpegFrame OutMpegAbs Kind Color ColorTableIndex ActiveLoop Comment BeatLoopSize CueMicrosec InPointSeekInfo OutPointSeekInfo ContentUUID", true),
    ("djmdDevice", "ID MasterDBID Name", true),
    ("djmdGenre", "ID Name", true),
    ("djmdHistory", "ID Seq Name Attribute ParentID DateCreated", true),
    ("djmdKey", "ID ScaleName Seq", true),
    ("djmdLabel", "ID Name", true),
    ("djmdMyTag", "ID Seq Name Attribute ParentID", true),
    ("djmdPlaylist", "ID Seq Name ImagePath Attribute ParentID SmartList", true),
    ("djmdSongHistory", "ID HistoryID ContentID TrackNo", true),
    ("djmdSongHotCueBanklist", "ID HotCueBanklistID ContentID TrackNo CueID InMsec InFrame InMpegFrame InMpegAbs OutMsec OutFrame OutMpegFrame OutMpegAbs Color ColorTableIndex ActiveLoop Comment BeatLoopSize CueMicrosec InPointSeekInfo OutPointSeekInfo HotCueBanklistUUID", true),
    ("djmdSongMyTag", "ID MyTagID ContentID TrackNo", true),
    ("djmdSongPlaylist", "ID PlaylistID ContentID TrackNo", true),
    ("djmdSongRelatedTracks", "ID RelatedTracksID ContentID TrackNo", true),
    ("djmdSongSampler", "ID SamplerID ContentID TrackNo", true),
    ("djmdSongTagList", "ID ContentID TrackNo", true),
];

pub const READ: &[(&str, &str, bool)] = &[
    ("djmdCategory", "ID MenuItemID Seq Disable InfoOrder", true),
    ("djmdColor", "ID ColorCode SortKey Commnt", true),
    ("djmdMenuItems", "ID Class Name", true),
    ("djmdSort", "ID MenuItemID Seq Disable", true),
    ("djmdProperty", "DBID DBVersion BaseDBDrive CurrentDBDrive DeviceID Reserved1 Reserved2 Reserved3 Reserved4 Reserved5 created_at updated_at", false),
];

const LIKES: (&str, &str) = ("djmdRecommendLike", "ID ContentID1 ContentID2 LikeRate DataCreatedH DataCreatedL");

const OTHERS: &[&str] = &[
    "agentNotification", "agentNotificationLog", "cloudAgentRegistry", "contentActiveCensor", "djmdActiveCensor", "djmdCloudExportPlaylist", "djmdCloudExportSongPlaylist",
    "djmdCloudFilterPlaylist", "djmdCloudProperty", "djmdHotCueBanklist", "djmdMixerParam", "djmdRecommendLike", "djmdRelatedTracks", "djmdSampler", "djmdSharedPlaylist",
    "djmdSharedPlaylistUser", "djmdSongRequestList", "hotCueBanklistCue", "imageFile", "settingFile", "uuidIDMap",
];

pub const NEWER: &str = "This Rekordbox library has a newer layout than this app knows. It can be read, but nothing was written. Look for an update of the app.";
pub const OLDER: &str = "This Rekordbox library has an older layout. It can be read, but nothing was written. Update Rekordbox, open it once and try again.";

pub fn all((_, names, full): &(&str, &'static str, bool)) -> Vec<&'static str> {
    let mut out: Vec<&str> = names.split(' ').collect();
    if *full {
        out.extend(FULL.split(' '));
    }
    out
}

pub fn version(con: &Connection) -> String {
    db::one(con, "select DBVersion from djmdProperty", &[]).map(|v| v.text()).unwrap_or_default()
}

pub fn writable(con: &Connection) -> Res<()> {
    let found = db::tables(con)?;
    match version(con).trim().parse::<i64>() {
        Ok(6000) => {}
        Ok(n) if n < 6000 => return refused(OLDER),
        _ => return refused(NEWER),
    }
    for item in KNOWN {
        if !found.iter().any(|t| t == item.0) {
            return refused(OLDER);
        }
        let (own, want) = (db::columns(con, item.0)?, all(item));
        if own.iter().any(|c| !want.contains(&c.as_str())) {
            return refused(NEWER);
        }
        if want.iter().any(|c| !own.iter().any(|o| o == c)) {
            return refused(OLDER);
        }
    }
    if found.iter().any(|t| t == LIKES.0) {
        let own = db::columns(con, LIKES.0)?;
        if own.iter().any(|c| !LIKES.1.split(' ').chain(FULL.split(' ')).any(|k| k == c)) {
            return refused(NEWER);
        }
    }
    for table in &found {
        if KNOWN.iter().chain(READ).any(|k| k.0 == table) || OTHERS.contains(&table.as_str()) {
            continue;
        }
        if db::columns(con, table)?.iter().any(|c| c.contains("ContentID") || c.contains("PlaylistID") || c.contains("CueID") || c.contains("MyTagID")) {
            return refused(NEWER);
        }
    }
    if db::one(con, "select count(*) from sqlite_master where type in ('trigger','view')", &[])?.int() != 0 {
        return refused(NEWER);
    }
    Ok(())
}

pub fn state(con: &Connection) -> &'static str {
    match writable(con) {
        Ok(()) => "ready",
        Err(crate::trouble::Trouble::Refused(why)) if why == OLDER => "older",
        Err(crate::trouble::Trouble::Refused(_)) => "newer",
        Err(_) => "damaged",
    }
}

pub fn completed(con: &Connection) -> Res<bool> {
    let found = db::tables(con)?;
    if !found.iter().any(|t| t == "djmdContent") {
        return Ok(false);
    }
    for item in KNOWN.iter().chain(READ) {
        let want = all(item);
        if !found.iter().any(|t| t == item.0) {
            con.execute_batch(&format!("create table \"{}\" ({})", item.0, want.join(",")))?;
            continue;
        }
        let own = db::columns(con, item.0)?;
        for name in want.iter().filter(|c| !own.iter().any(|o| o == *c)) {
            let kind = if *name == "rb_local_deleted" { "INTEGER DEFAULT 0" } else { "" };
            con.execute_batch(&format!("alter table \"{}\" add column \"{name}\" {kind}", item.0))?;
        }
    }
    Ok(true)
}

pub fn sound(con: &Connection, whole: bool) -> Res<bool> {
    let ask = if whole { "pragma integrity_check(1)" } else { "pragma quick_check(1)" };
    match db::one(con, ask, &[]) {
        Ok(Val::Text(t)) => Ok(t == "ok"),
        _ => Ok(false),
    }
}
