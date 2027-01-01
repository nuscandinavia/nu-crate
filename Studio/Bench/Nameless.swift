import AppKit
import StudioKit

@main struct Nameless {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let f = try Fixture(6)
        let kept = f.folder.appendingPathComponent("02 Low.Tide.wav")
        try FileManager.default.copyItem(at: f.folder.appendingPathComponent("one.wav"), to: kept)
        let ids = f.tracks.map { $0["id"] as! String }
        f.tracks[1].merge(["title": "01 Paper Moon", "untitled": true, "duration": 0, "path": f.folder.appendingPathComponent("gone/01 Paper Moon.wav").path]) { $1 }
        f.tracks[2].merge(["title": "02 Low.Tide", "untitled": true, "duration": 1, "path": kept.path]) { $1 }
        f.tracks[3].merge(["duration": 0]) { $1 }
        try f.write()
        let bytes = f.file("catalog.json")!
        let fast = LibrarySource.read(bytes), slow = try JSONDecoder().decode(LibrarySource.self, from: bytes)
        f.check("both readers agree", fast?.tracks == slow.tracks, "\(fast?.tracks.count ?? -1)")
        let lib = try f.library()
        lib.choose("all")
        f.check("every song is listed", lib.entries.count == 6, "\(lib.entries.count)")
        let gone = lib.tracks[ids[1]]!, here = lib.tracks[ids[2]]!, named = lib.tracks[ids[3]]!
        f.check("a file name stands in for the title", gone.title == "01 Paper Moon" && gone.unnamed && here.unnamed && !named.unnamed)
        f.check("an unknown length stays blank", gone.clock == "" && here.clock == "0:01" && lib.tracks[ids[0]]!.clock == "2:00")
        f.check("the file gets no title from its name", FileTags.values(gone)["title"] == "" && FileTags.values(named)["title"] == named.title)
        lib.query = "paper moon"
        lib.applyQuery()
        f.check("the search finds it", lib.entries.map(\.track) == [ids[1]], "\(lib.entries.count)")
        lib.query = ""
        lib.applyQuery()
        for down in [false, true] {
            lib.arrange("Time")
            precondition(lib.reversed == down)
            f.check("unknown lengths come last\(down ? " turned around" : "")", Set(lib.entries.suffix(2).map(\.track)) == [ids[1], ids[3]], "\(lib.entries.map(\.track))")
        }
        func plan() -> [String: Any] {
            let whole = PublishRequest(lib).plan().flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            return ((whole?["tracks"] as? [[String: Any]])?.first?["write"] as? [String: Any]) ?? [:]
        }
        lib.patchInfo(id: ids[1]) { $0.rating = 4 }
        f.check("another edit leaves the title alone", Set(plan().keys) == ["rating"], "\(plan())")
        lib.patchInfo(id: ids[1]) { $0.title = "Paper Moon" }
        f.check("a typed title is sent as the first one", plan()["title"] as? [String] == ["", "Paper Moon"], "\(plan())")
        f.check("a typed title goes to the file", !lib.tracks[ids[1]]!.unnamed && FileTags.values(lib.tracks[ids[1]]!)["title"] == "Paper Moon")
        let again = try f.library()
        f.check("the edit is there after a restart", again.tracks[ids[1]]!.title == "Paper Moon" && again.tracks[ids[1]]!.rating == 4)
        f.check("undo", lib.undoBrowserEdit() && lib.tracks[ids[1]]!.unnamed && plan()["title"] == nil, "\(lib.tracks[ids[1]]!.title)")
        f.change(ids[2], ["title": "Low Tide", "untitled": false])
        try f.write()
        let after = try f.library()
        f.check("a new title from Rekordbox is a title", !after.tracks[ids[2]]!.unnamed && after.tracks[ids[1]]!.unnamed)
        f.finish()
    }
}
