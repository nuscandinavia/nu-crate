import AppKit
import StudioKit

@main struct Adding {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let f = try Fixture(4)
        let mix = try f.drums("Mix", 8, [1, 2, 3, 4, 5, 6])
        let other = try f.drums("Other", 8, [1, 3, 5])
        f.change("1000", ["path": mix, "duration": 8, "title": "Mix", "untitled": true])
        f.change("1001", ["path": other, "duration": 8])
        f.lists = [f.shelf("10", "Empty", [])]
        try f.write()
        let lib = try f.library()
        lib.choose("all")
        try paths(f, lib)
        try draft(f, lib)
        try duplicates(f, lib, mix)
        dates(f, lib)
        f.finish()
    }

    @MainActor static func paths(_ f: Fixture, _ lib: Library) throws {
        let added = AddedStore(f.folder, saves: false)
        let upper = f.folder.appendingPathComponent("SET.wav"), lower = f.folder.appendingPathComponent("set.wav")
        var local = f.track("2000", 0)
        local["path"] = upper.path
        let _: UInt64 = try added.ask(["do": "drop", "songs": [["song": local]]])
        func layer(_ paths: [URL]) throws -> [AddedMove] {
            let songs = try paths.enumerated().map { at, url in
                var row = f.track("\(3000 + at)", at)
                row["path"] = url.path
                return try JSONDecoder().decode(Song.self, from: JSONSerialization.data(withJSONObject: row))
            }
            return added.layer(LibrarySource(tracks: songs, lists: [], facts: .init()), lib.removals, fresh: true).moves
        }
        f.check("unknown case variants stay separate", try layer([lower]).isEmpty)
        f.check("the exact path wins over an unknown variant", try layer([lower, upper]).first?.to == "3001")
        try Data([1]).write(to: upper)
        if !FileManager.default.fileExists(atPath: lower.path) {
            try Data([2]).write(to: lower)
            f.check("different files stay separate", try layer([lower]).isEmpty)
            try FileManager.default.removeItem(at: lower)
            try FileManager.default.linkItem(at: upper, to: lower)
        }
        f.check("two spellings of the same file still merge", try layer([lower]).first?.to == "3000")
    }

    @MainActor static func draft(_ f: Fixture, _ lib: Library) throws {
        let sheet = TagSheet.shared, lock = f.folder.appendingPathComponent(".changes.json.lock")
        let id = lib.entries[2].track
        lib.select(lib.entries[2])
        lib.editTags([id])
        sheet.type("Draft title", in: "title")
        sheet.type("Draft comment", in: "comment")
        let draft = sheet.typed
        try FileManager.default.createDirectory(at: lock, withIntermediateDirectories: false)
        sheet.turn(1)
        f.check("a failed Next keeps the track and the draft", sheet.ids == [id] && lib.selected == id && sheet.typed == draft && lib.history.isEmpty)
        f.check("a failed Save keeps the sheet open with the error", !sheet.save() && lib.panel == .tags && sheet.problem == lib.message && !lib.message.isEmpty && sheet.typed == draft)
        try FileManager.default.removeItem(at: lock)
        f.check("retry saves both fields once", sheet.save() && lib.panel == nil && lib.history.count == 1 && lib.tracks[id]?.title == draft["title"] && lib.tracks[id]?.comment == draft["comment"])
        sheet.shut()
        lib.undoBrowserEdit()
    }

    @MainActor static func duplicates(_ f: Fixture, _ lib: Library, _ mix: String) throws {
        let copy = f.folder.appendingPathComponent("Mix (1).wav")
        try FileManager.default.copyItem(at: URL(fileURLWithPath: mix), to: copy)
        let folder = f.folder.appendingPathComponent("Drop")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let other = folder.appendingPathComponent("Other.wav")
        try FileManager.default.copyItem(at: copy, to: other)
        let before = lib.tracks["1000"], count = lib.history.count, depth = lib.undoDepth
        let files = FileTags(folder: f.folder.appendingPathComponent("filetags"), allowed: { $0 == mix })
        lib.files = files
        lib.addFiles([copy, other], to: .list("10", nil))
        f.wait(10) { lib.panel == .added }
        guard let question = AddedSongs.question else { return f.check("a duplicate needs a choice", false, lib.message) }
        f.check("only the different recording needs a choice", question.here == [0: "1000"] && question.like == [1])
        lib.panel = nil
        AddedSongs.question = nil
        f.check("cancel leaves the track and journal alone", lib.tracks["1000"] == before && lib.history.count == count && lib.undoDepth == depth)
        f.check("cancel queues no file write", !files.busy && files.written == 0 && files.waiting == 0)
        lib.files = nil
        lib.add(question.find, to: question.target, here: question.here)
        f.check("accept fills the missing title and adds both tracks", lib.tracks["1000"]?.title == "Mix (1)" && lib.whole.lists.first?.ids == ["1000", "1001"])
        f.check("one undo restores the title and playlist", lib.undoBrowserEdit() && lib.tracks["1000"] == before && lib.whole.lists.first?.ids == [] && lib.undoDepth == depth)
        lib.add(question.find, to: .collection, here: question.here)
        f.check("a fill alone is also undoable", lib.tracks["1000"]?.title == "Mix (1)" && lib.undoBrowserEdit() && lib.tracks["1000"] == before && lib.undoDepth == depth)
    }

    @MainActor static func dates(_ f: Fixture, _ lib: Library) {
        let date = "03/04/2026", sheet = TagSheet.shared
        BrowserField.release.save(date, original: lib.tracks["1000"]!, ids: ["1000"], camelot: true, in: lib)
        lib.editTags(["1001", "1002"])
        sheet.type(date, in: "released")
        let expected = Region.monthFirst() ? "2026-03-04" : "2026-04-03"
        f.check("both editors follow the Mac region (\(expected))", sheet.save() && ["1000", "1001", "1002"].allSatisfy { lib.tracks[$0]?.released == expected })
        sheet.shut()
    }
}
