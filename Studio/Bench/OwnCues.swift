import AppKit
import StudioKit

@main struct OwnCues {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let f = try Fixture(9)
        f.tracks[0].merge(["hot": ["A": 0, "B": 24, "C": 40], "memory": [0, 24, 40, 100]]) { $1 }
        f.tracks[1].merge(["hot": [String: Double](), "memory": [Double]()]) { $1 }
        f.tracks[2].merge(["hot": ["A": 0, "B": 24, "C": 40], "memory": [0, 24, 40, 100]]) { $1 }
        let laid = CueKernel.plan(bpm: 120, first: 0, duration: 120, hot: ["C": 66, "E": 110], memory: [])!
        for n in [4, 5] { f.tracks[n].merge(["bpm": 120, "first": 0, "duration": 120, "hot": laid.hot, "memory": laid.memory, "genre": ""]) { $1 } }
        f.tracks[5]["memory"] = laid.memory.filter { $0 != 66 }
        try f.write()
        let lib = try f.library(), deck = lib.units[0]
        func open(_ id: String, at t: Double) {
            lib.load(id, to: 1)
            f.wait { deck.loaded }
            deck.seek(t)
        }
        open("1000", at: 60)
        deck.setHot("D")
        f.check("a new pad leaves the others alone", deck.hot == ["A": 0, "B": 24, "C": 40, "D": 60] && deck.memory == [0, 24, 40, 100], "\(deck.hot) \(deck.memory)")
        f.check("the saved song is the same", lib.tracks["1000"]!.hot == deck.hot && lib.tracks["1000"]!.memory == deck.memory)
        deck.setHotColor("D", 5)
        deck.reassign("D", to: "F")
        f.check("a new letter takes only its own cue and color along", deck.hot == ["A": 0, "B": 24, "C": 40, "F": 60] && deck.colors.hot["F"] == 5 && deck.colors.hot["D"] == nil, "\(deck.hot) \(deck.colors)")
        deck.nudgeGrid(0.01)
        f.check("a grid edit makes no cues", deck.hot.count == 4 && deck.memory.count == 4 && deck.error == nil, "\(deck.hot) \(deck.memory) \(deck.error ?? "")")
        open("1001", at: 16)
        deck.setHot("A")
        f.check("an empty song gets one cue", deck.hot == ["A": 16] && deck.memory.isEmpty, "\(deck.hot) \(deck.memory)")
        deck.seek(8)
        deck.setHot("H")
        f.check("pads have no fixed order", deck.hot == ["A": 16, "H": 8], "\(deck.hot) \(deck.error ?? "")")
        lib.patchInfo(id: "1002") { $0.bpm = 121 }
        f.check("a tempo in the list makes no cues", lib.tracks["1002"]!.hot.count == 3 && lib.tracks["1002"]!.memory.count == 4, "\(lib.tracks["1002"]!.memory)")
        let plan = CuePlan(bpm: 120, first: 0, hot: ["B": 0, "C": 32], memory: [0, 32], pinkHot: [], pinkMemory: [])
        lib.applyCues([("1003", CuePlan(bpm: 120, first: 0, hot: ["C": 48, "B": 16], memory: plan.memory, pinkHot: [], pinkMemory: []))], action: "Analyze")
        open("1003", at: 64)
        deck.setHot("C")
        f.check("cues of the profile still move together", deck.hot["C"] == 64 && deck.hot["B"] != 16, "\(deck.hot)")
        for (id, together) in [("1004", true), ("1005", false)] {
            open(id, at: 65.5)
            let before = deck.hot
            deck.setHot("C")
            let moved = Set(before.keys.filter { abs(deck.hot[$0]! - before[$0]!) > 0.1 })
            f.check(together ? "imported cues that follow the profile move together" : "imported cues of another layout stay", moved == (together ? ["A", "B", "C"] : ["C"]) && deck.hot["C"] == 65.5, "\(before) \(deck.hot) \(deck.error ?? "")")
            f.check("B sits 16 bars ahead", !together || abs(deck.hot["C"]! - deck.hot["B"]! - 32) < 0.001 && deck.memory.contains { abs($0 - deck.hot["B"]!) < 0.001 }, "\(deck.hot) \(deck.memory)")
        }
        try refresh(f, lib)
        f.finish()
    }

    @MainActor static func refresh(_ f: Fixture, _ lib: Library) throws {
        let one = lib.units[0], two = lib.units[1]
        lib.load("1006", to: 1)
        lib.load("1007", to: 2)
        func update() throws -> LibraryUpdate {
            var next = try LibraryUpdate(LibrarySource.read(f.bytes())!, lib.history)
            next.compare(lib.tracks)
            return next
        }
        f.change("1006", ["title": "Another file", "path": two.path, "artwork": "other.jpg"])
        f.change("1007", ["title": "Another UUID", "uuid": "other"])
        f.change("1008", ["title": "Arrived"])
        let next = try update(), old = one.path, edits = lib.history.count
        one.playPause()
        f.check("play starts during refresh", one.playing && lib.adopt(next))
        f.check("the playing file keeps its labels and cover", one.playing && one.path == old && one.title == "Track 6" && one.artwork == nil)
        f.check("an unrelated track arrives immediately", lib.tracks["1008"]?.title == "Arrived")
        f.check("a changed UUID keeps the loaded song separate even when paused", two.title == "Track 7")
        f.check("the replacement has no loaded deck or deck menu target", lib.loaded["1006"] == nil && lib.song(on: two) == nil)
        one.clear("C")
        two.clear("C")
        f.check("neither old deck writes cues to its replacement", lib.history.count == edits && lib.tracks["1006"]?.hot["C"] == 32 && lib.tracks["1007"]?.hot["C"] == 32)
        f.check("a stale edit asks for a reload", lib.message.contains("Reload"))
        one.pause()
        lib.patchInfo(id: "1006") { $0.title = "Edited in the browser" }
        f.check("browser edits do not relabel the paused deck", one.title == "Track 6")
        lib.load("1007", to: 1)
        one.seek(16)
        one.setHot("D")
        f.check("the reloaded deck can edit without changing the old deck", lib.tracks["1007"]?.hot["D"] == 16 && two.hot["D"] == nil)
        two.seek(8)
        two.setHot("E")
        f.check("the old deck cannot edit the new deck", one.hot["E"] == nil && lib.tracks["1007"]?.hot["E"] == nil)
        one.playPause()
        f.change("1007", ["title": "Renamed"])
        f.check("an ordinary refresh follows the playing song only", try lib.adopt(update()) && one.playing && one.title == "Renamed" && two.title == "Track 7")
        one.pause()
        f.change("1007", ["hot": ["C": 28], "first": 0.5, "uuid": "third", "path": old])
        let before = one.hot
        f.check("a replacement grid stays off both paused decks", try lib.adopt(update()) && one.hot == before && two.hot["C"] == nil && one.first == 0 && two.first == 0)
    }
}
