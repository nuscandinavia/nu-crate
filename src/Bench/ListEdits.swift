import AppKit
import StudioKit

@main struct ListEdits {
    @MainActor static func main() throws {
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let f = try Fixture(12)
        f.lists = []
        for n in [4, 5] {
            f.change("100\(n)", ["path": try f.drums("track\(n)", 3, [0, 0.5, 1, 1.5, 2]), "duration": 3, "memory": [0.5], "hot": ["A": 0.5]])
        }
        try f.write()
        UsbKeep.apart = f.folder
        let lib = try f.library()
        lib.choose("all")
        lib.load("1000", to: 1)
        lib.load("1001", to: 2)
        let a = lib.units[0], b = lib.units[1]
        lib.patchInfo(id: a.id) { $0.rating = 4 }
        a.seek(64)
        a.addMemory()
        lib.active = 1
        lib.undo()
        f.check("Undo takes the cue before the rating", a.memory == [0, 32] && lib.tracks[a.id]?.rating == 4)
        lib.undo()
        f.check("Undo then takes the rating", lib.tracks[a.id]?.rating == 0)
        lib.redo()
        f.check("Redo takes the last undo first", lib.tracks[a.id]?.rating == 4 && a.memory == [0, 32])
        lib.redo()
        f.check("Redo restores the cue after the rating", a.memory.contains(64) && lib.tracks[a.id]?.memory == a.memory)
        lib.undo()
        lib.undo()
        a.seek(64)
        a.addMemory()
        b.seek(96)
        b.addMemory()
        lib.active = 1
        lib.undo()
        f.check("Undo follows the newest deck even after focus moves", b.memory == [0, 32] && a.memory.contains(64))
        lib.undo()
        f.check("the other deck keeps its own undo", a.memory == [0, 32])
        lib.redo()
        f.check("Redo follows the last undone deck", a.memory.contains(64) && b.memory == [0, 32])
        lib.redo()
        a.undo()
        f.check("deck Undo stays local", a.memory == [0, 32] && b.memory.contains(96))
        lib.patchInfo(id: b.id) { $0.rating = 1 }
        lib.redo()
        f.check("a fresh edit clears Redo", a.memory == [0, 32])
        lib.load("1007", to: 1)
        lib.active = 2
        lib.undo()
        f.check("a newer load comes before an edit on another deck", a.id == "1000" && lib.tracks[b.id]?.rating == 1)
        lib.undo()
        lib.redo()
        f.check("the rating comes before redoing the load", a.id == "1000" && lib.tracks[b.id]?.rating == 1)
        lib.redo()
        f.check("Redo restores the load", a.id == "1007" && b.id == "1001")

        lib.patchInfo(id: "1002") { $0.rating = 3 }
        lib.patchInfo(id: "1003") { $0.rating = 2 }
        let publish = Publishing(nil, rekordbox: { false }, agents: { [] })
        publish.enter(lib)
        f.wait { publish.plan != nil }
        let tracks = publish.plan?.tracks ?? []
        f.check("publish has both ratings", Set(tracks.map(\.id)).isSuperset(of: ["1002", "1003"]))
        publish.pick("1002", false)
        publish.pick(Removals.songsRow, false)
        publish.leaveAll()
        publish.pick(SetSend.row, false)
        f.check("all tracks left out", tracks.allSatisfy { !publish.chosen($0, []) })
        publish.putBack()
        f.check("Put back respects removed tracks and sets", !publish.chosen(Removals.songsRow) && !publish.chosen(SetSend.row))
        f.check("Put back restores only previously chosen tracks", !publish.chosen("1002") && publish.chosen("1003"))

        let first = lib.beginDrag("1000", ["1000", "1001"])
        let song = DeckDropTarget.prefix + "1000"
        f.check("a deck or Matching drag adds only its track", lib.take([.song(song)], on: TagStore.folder) && lib.tagList == ["1000"])
        let second = lib.beginDrag("1000", ["1000", "1002"])
        lib.endDrag(first)
        f.check("only the current browser drag expands", lib.drop([first], on: TagStore.folder) && lib.tagList == ["1000"] &&
                lib.drop([second], on: TagStore.folder) && lib.tagList == ["1000", "1002"])
        f.check("a deck receives the pressed song", DeckDropTarget.identifier([second]) == "1000")
        f.check("a broken drag token is refused", DeckDropTarget.identifier([song + ":bad"]) == nil && DeckDropTarget.identifier([DeckDropTarget.prefix]) == nil)
        lib.endDrag(second)
        lib.clearTags()
        let draft = SmartDraft(name: "Top tracks", all: true, rows: [SmartRow(property: "rating", operator: 3, left: "3")])
        try lib.smartSave(draft, id: nil, parent: nil)
        let list = lib.folder
        lib.undo()
        lib.undo()
        f.check("Undo takes the smart playlist and then the Tag List", !lib.lists.contains { $0.id == list } && lib.tagList == ["1000", "1002"])
        lib.redo()
        f.check("Redo takes the Tag List before the playlist", lib.tagList.isEmpty && !lib.lists.contains { $0.id == list })
        lib.redo()
        f.check("Redo restores the original smart playlist ID", lib.lists.contains { $0.id == list && $0.name == "Top tracks" })
        if let smart = lib.lists.first(where: { $0.id == list }) {
            lib.smartDelete(smart)
            lib.undo()
            f.check("Undo restores a deleted intelligent playlist", lib.lists.contains { $0.id == list && $0.name == "Top tracks" })
            lib.redo()
            f.check("Redo deletes only that intelligent playlist", !lib.lists.contains { $0.id == list })
            lib.undo()
        }
        lib.undo()
        lib.choose("all")
        try deletedPlaylists(f)
        f.check("the first heading and outer inset have no track", (0..<33).allSatisfy { MatchList.hit(Double($0), titles: [0]) == nil })
        f.check("More matches has no song menu", (79..<107).allSatisfy { MatchList.hit(Double($0), titles: [0, 1]) == nil })
        f.check("songs border the heading", MatchList.hit(78.9, titles: [0, 1]) == 0 && MatchList.hit(107, titles: [0, 1]) == 1)

        lib.selected = "1004"
        let usb = UsbModel(lib, view: false)
        let single = usb.local.rows.first { $0.name.contains("Track 4") }
        f.check("USB offers the selected track unchecked", single?.item.ids == ["1004"] && usb.selected.isEmpty && usb.plan.songs.isEmpty)
        if let single { usb.selected.insert(single.id) }
        f.wait { !usb.checking }
        f.check("USB picks exactly one track", usb.plan.songs == ["1004"] && usb.summary.hasPrefix("1 track"))
        let drive = f.folder.appendingPathComponent("single")
        try FileManager.default.createDirectory(at: drive, withIntermediateDirectories: true)
        usb.inspect(drive)
        f.wait { !usb.reading && !usb.checking }
        usb.start()
        f.wait(45) { !usb.busy }
        f.check("the one-track export verifies", usb.receipt?.verified == true && usb.receipt?.tracks == 1, usb.message)
        let small = Shelf(id: "small", name: "Warm up", parent: "root", order: 0, kind: 0, ids: ["1005"], unavailable: false)
        let large = Shelf(id: "large", name: String(repeating: "x", count: 32 * 1024 * 1024), parent: "root", order: 1, kind: 0, ids: ["1004"], unavailable: false)
        lib.custom = [small, large]
        let huge = UsbModel(lib, view: false)
        let root = f.folder.appendingPathComponent("blank")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        huge.inspect(root)
        f.wait { !huge.reading }
        huge.selected = [large.id]
        huge.start()
        f.wait(15) { !huge.checking }
        f.check("check counts playlist bytes and explains the limit", !huge.checking && !huge.ready && huge.phase == .idle && huge.message.contains("fewer tracks") && huge.message.contains("split"), huge.message)
        huge.selected = [small.id]
        huge.selected.insert(UsbModel.track)
        f.check("one track and the existing playlist have the exact combined count", huge.plan.songs == ["1004", "1005"] && huge.summary.hasPrefix("1 playlist") && huge.summary.contains("2 tracks"))
        f.check("the selected track stays out of remembered playlists", huge.choice.lists == [small.id] && huge.choice.songs == ["1004"])
        huge.selected.remove(UsbModel.track)
        f.wait { !huge.checking }
        f.check("a smaller choice recovers without a queued write", huge.selected == [small.id] && huge.ready && huge.phase == .idle && huge.message.isEmpty, huge.message)

        let songs = f.tracks
        f.tracks = []
        try f.write()
        let empty = try f.library(), intro = IntroGate(), place = TakeOver.Place(state: .ready)
        f.check("a location alone does not confirm an empty library", intro.found(empty, place) == .reading)
        FirstNews.shared.tell(.reading)
        FirstNews.shared.count(5, 12)
        f.check("a located file may still be reading", intro.found(empty, place) == .reading && FirstNews.shared.progress?.done == 5 && FirstNews.shared.progress?.of == 12)
        FirstNews.shared.tell(.failed("Read error"))
        f.check("a failed read is distinct from empty", intro.found(empty, place) == .failed)
        FirstNews.shared.tell(.ready)
        f.check("a completed zero-row read is empty", intro.found(empty, place) == .empty && FirstNews.shared.progress == nil)
        f.check("a missing library stays distinct", intro.found(empty, .init()) == .missing)
        f.tracks = Array(songs.prefix(3))
        f.tracks[0]["path"] = ""
        try f.write()
        let refresh = LibraryRefresh(empty, library: f.folder)
        refresh.welcome = true
        refresh.prepare(try Library.readCatalog(f.folder.appendingPathComponent("catalog.json")))
        f.wait { empty.units[0].loaded }
        f.check("late completion skips an unavailable first track", empty.selected == "1001" && empty.units[0].id == "1001")
        empty.eject(1)
        IntroGate.afterRead(empty)
        empty.selected = "1002"
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.15))
        f.check("a selection made while waiting stays put", empty.selected == "1002" && !empty.units[0].loaded)
        FirstNews.shared.tell(.idle)
        f.finish()
    }

    @MainActor static func deletedPlaylists(_ f: Fixture) throws {
        let lib = try f.library()
        let keys = KeyboardPlans.shared, hands = MidiCommands(lib, keys.commands.map(\.act), KeyCommands.hands)
        func press(_ text: String) {
            guard let index = keys.command(KeyStroke(text)) else { return f.check("shortcut \(text) exists", false) }
            let deck = keys.commands[index].deck
            hands.key(index, deck, down: true)
            hands.key(index, deck, down: false)
        }
        let first = Shelf(id: "one", name: "Early", parent: "root", order: 1, kind: 0, ids: ["1000"], unavailable: false)
        let middle = Shelf(id: "two", name: "Late", parent: "root", order: 2, kind: 0, ids: ["1002", "1001", "1002"], unavailable: false)
        let last = Shelf(id: "three", name: "Late", parent: "root", order: 3, kind: 0, ids: [], unavailable: false)
        let lists = [first, middle, last]
        f.check("ordinary playlists are saved", lib.persist(lists))
        lib.choose(middle.id)
        f.check("the time total counts repeated rows", lib.trackTimes.label(lib.selection.rows) == "6 min")
        lib.lead(0)
        lib.toggleSelection(2)
        f.check("the selection total counts both occurrences", lib.trackTimes.label(lib.selection.rows) == "4 min")
        lib.selected = "1001"
        ShelfMenu.delete(middle, in: lib)
        f.check("deleting an open playlist leaves its songs", lib.custom == [first, last] && lib.folder == "all" && lib.tracks["1001"] != nil)
        press("command + z")
        f.check("Undo returns the same list, position, selection and repeated tracks", lib.custom == lists && lib.folder == middle.id && lib.selected == "1001")
        press("shift + command + z")
        f.check("Redo deletes the correct same-named playlist", lib.custom == [first, last] && lib.folder == "all")
        lib.undo()
        lib.add("1003", to: middle.id)
        guard let expanded = lib.custom.first(where: { $0.id == middle.id }) else { return f.check("the target playlist exists after undo", false) }
        ShelfMenu.delete(expanded, in: lib)
        lib.undo()
        f.check("Undo restores a playlist with its latest addition", lib.custom.first { $0.id == middle.id }?.ids == middle.ids + ["1003"])
        lib.undo()
        f.check("Undo then removes only that addition", lib.custom == lists)
        lib.choose(first.id)
        ShelfMenu.delete(last, in: lib)
        ShelfMenu.delete(middle, in: lib)
        lib.undo()
        lib.undo()
        f.check("Undo restores two deletions including an empty list without changing the open list", lib.custom == lists && lib.folder == first.id)
        lib.redo()
        lib.redo()
        f.check("Redo preserves the order of two deletions", lib.custom == [first] && lib.folder == first.id)
        lib.undo()
        let other = try f.library()
        f.check("another copy sees the restored playlist", other.custom == [first, middle])
        let renamed = first.named("New name")
        f.check("a second window can rename another playlist", other.persist([renamed, middle]))
        lib.undo()
        f.check("restoring one list keeps another copy's edits", lib.custom == [renamed, middle, last])
        let changed = last.named("Edited elsewhere"), fresh = try f.library()
        f.check("another copy can edit the restored list", fresh.persist([renamed, middle, changed]))
        lib.redo()
        let saved = try f.library()
        f.check("Redo refuses a conflicting delete on disk", saved.custom == [renamed, middle, changed] && lib.message.contains("another copy"))
        f.check("test playlists can be removed cleanly", saved.persist([]))
    }
}
