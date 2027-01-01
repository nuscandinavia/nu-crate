import AppKit
import StudioKit

@main struct GridFollow {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let f = try Fixture(6)
        let laid = CueKernel.plan(bpm: 120, first: 0.2, duration: 120, hot: ["C": 66.2, "E": 110.2], memory: [])!
        for n in 0..<6 {
            f.tracks[n].merge(["bpm": 120, "first": 0.2, "duration": 120, "hot": laid.hot, "memory": laid.memory, "genre": ""]) { $1 }
        }
        f.tracks[4].merge(["hot": ["B": 40.0, "C": 66.2, "G": 90.0], "memory": [66.2, 0.1]]) { $1 }
        try f.write()
        let lib = try f.library(), deck = lib.units[0]
        func open(_ id: String, at t: Double) -> (hot: [String: Double], memory: [Double]) {
            lib.load(id, to: 1)
            f.wait { deck.loaded }
            deck.seek(t)
            return (deck.hot, deck.memory)
        }
        func near(_ a: Double?, _ b: Double) -> Bool { a.map { abs($0 - b) < 0.0015 } ?? false }
        func moved(_ before: (hot: [String: Double], memory: [Double]), _ by: Double) -> Bool {
            deck.hot.keys == before.hot.keys && before.hot.allSatisfy { near(deck.hot[$0.key], $0.value + ($0.key == "G" ? 0 : by)) }
                && before.memory.filter { $0 + by >= 0 }.allSatisfy { t in deck.memory.contains { near($0, t + by) } }
        }
        func onGrid(_ t: Double, bar: Bool = false) -> Bool { abs((t - deck.first).remainder(dividingBy: bar ? 4 * deck.beat : deck.beat)) < 0.0015 }

        var before = open("1000", at: 66.2 - 0.28)
        deck.setGrid()
        f.check("C lands on the new beat, the others follow", near(deck.hot["C"], 65.92) && moved(before, -0.28), "\(before) \(deck.hot) \(deck.memory) \(deck.error ?? "")")
        f.check("C starts a bar", onGrid(65.92, bar: true), "\(deck.first)")
        f.check("the history names the cue", lib.history.last?.action == "Align beat at C" && lib.history.last?.placed == "C", lib.history.last?.action ?? "")
        f.check("the saved song is the same", lib.tracks["1000"]!.hot == deck.hot && lib.tracks["1000"]!.first == deck.first)
        deck.undo()
        f.check("one step back restores all", deck.hot == before.hot && deck.memory == before.memory, "\(deck.hot)")

        before = open("1001", at: 66.2 + 0.93)
        deck.setGrid()
        f.check("up to two beats after the cue", near(deck.hot["C"], 67.13) && moved(before, 0.93) && onGrid(67.13, bar: true), "\(deck.hot) \(deck.first)")

        before = open("1002", at: 66.2 - 0.52)
        deck.setDownbeat()
        f.check("a bar takes the cue along", near(deck.hot["C"], 65.68) && moved(before, -0.52) && onGrid(65.68, bar: true), "\(deck.hot) \(deck.first)")

        before = open("1003", at: 66.2 + 5.1)
        deck.setGrid()
        f.check("far from every cue only the beat moves", near(deck.hot["C"], 66.3) && moved(before, 0.1) && lib.history.last?.action == "Align beat", "\(deck.hot) \(lib.history.last?.action ?? "")")

        let old = open("1004", at: 66.2 - 0.3), free = !deck.guarded
        deck.setGrid()
        f.check("cues of another layout keep their distances", near(deck.hot["C"], 65.9) && near(deck.hot["B"], 39.7) || free, "\(old) \(deck.hot) \(deck.memory)")
        f.check("nothing is lost at the start", deck.memory.allSatisfy { $0 >= 0 } && (deck.memory.count == 2 || free), "\(deck.memory)")

        before = open("1005", at: 110.2 - 0.4)
        deck.setGrid()
        f.check("the second drop does the same", near(deck.hot["E"], 109.8) && moved(before, -0.4), "\(deck.hot)")
        f.finish()
    }
}
