import AppKit
import SwiftUI
import StudioKit

@main struct SavedLoops {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let f = try Fixture(12)
        try data(f)
        try saving(f)
        try editing(f)
        try guarded(f)
        try lettered(f)
        try playing(f)
        f.finish()
    }

    static func raw(_ kind: Int, _ at: Int, _ end: Int, _ beats: Int, active: Bool = false) -> [String: Any] {
        ["kind": kind, "time_ms": at, "color_id": 0, "color_code": 0, "loop_numerator": beats, "loop_denominator": beats > 0 ? 1 : 0,
         "loop_time_ms": end, "active_loop": active, "comment": ""]
    }

    @MainActor static func data(_ f: Fixture) throws {
        for id in ["1003", "1007", "1008"] {
            f.change(id, ["protected": true, "hot": ["C": 32, "D": 64], "memory": [0, 32, 64],
                          "rawCues": [raw(3, 32000, 48000, 32), raw(0, 64000, 65500, 0), raw(4, 64000, 80000, 32, active: true)]])
        }
        try f.write()
        let lib = try f.library(), deck = lib.units[0]
        func song() -> Song { lib.tracks["1003"]! }
        func near(_ a: Double?, _ b: Double) -> Bool { a.map { abs($0 - b) < 0.0005 } == true }
        lib.load("1003", to: 1)
        let start = deck.loops
        f.check("loops from Rekordbox reach the deck", start.hot == ["C": .init(end: 48, beats: 32)] && start.memory == [.init(at: 64, end: 65.5, beats: 0)]
            && start.active == .init(at: 64, end: 80, beats: 32) && song().cueLoops == nil, "\(start)")
        deck.nudgeGrid(0.012)
        f.check("a grid nudge takes them along", near(deck.loops.hot["C"]?.end, 48.012) && near(deck.loops.memory.first?.at, 64.012)
            && near(deck.loops.active?.end, 80.012) && song().cueLoops == deck.loops, "\(deck.loops) \(deck.error ?? "")")
        let words = CueDifference(lib.original["1003"]!, song()).layout
        f.check("and is told as a grid nudge", words == ["Grid +12 ms"], "\(words)")
        deck.undo()
        f.check("undo leaves nothing behind", deck.loops == start && song().cueLoops == nil && lib.tracks["1003"]!.sameCues(lib.original["1003"]!))
        deck.clear("C")
        f.check("a cleared cue loses its loop", deck.loops.hot.isEmpty && song().cueLoops == nil && song().loops.hot.isEmpty)
        deck.undo()
        deck.reassign("C", to: "E")
        f.check("a renamed cue keeps its loop", deck.loops.hot["E"]?.beats == 32 && deck.loops.hot["C"] == nil && song().cueLoops?.hot["E"] != nil, "\(deck.loops)")
        deck.undo()
        deck.turnBPM(2)
        f.check("a doubled tempo doubles the beats", deck.loops.hot["C"] == .init(end: 48, beats: 64), "\(deck.loops)")
        let again = try f.library()
        f.check("a restart keeps them", again.tracks["1003"]!.loops.same(deck.loops))
        again.load("1003", to: 1)
        f.check("on the deck too", again.units[0].loops.same(deck.loops) && again.tracks["1003"]!.guarded && !again.tracks["1004"]!.guarded)
        let plain = try JSONEncoder().encode(again.tracks["1004"]!)
        f.check("a song without loops writes no new field", plain.range(of: Data("cueLoops".utf8)) == nil)
    }

    @MainActor final class Case {
        let f: Fixture, lib: Library, deck: Deck, id: String
        var actions = [String]()
        init(_ f: Fixture, _ id: String) throws {
            (self.f, self.id) = (f, id)
            lib = try f.library()
            deck = lib.units[0]
            lib.load(id, to: 1)
            let save = deck.onEdit
            deck.onEdit = { [unowned self] deck, action in actions.append(action); save?(deck, action) }
        }
        var song: Song { lib.tracks[id]! }
        var layout: [Double] { deck.hot.sorted { $0.key < $1.key }.map(\.value) + deck.memory + [deck.first, deck.bpm] }
        func run(_ seconds: Double) { let end = Date().addingTimeInterval(seconds); while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004)) } }
        func check(_ name: String, _ ok: Bool) {
            f.check(name, ok, "\(deck.loops) hot \(deck.hot) memory \(deck.memory) loop \(String(describing: deck.runningLoop)) at \(deck.position) beats \(deck.loopBeats) error \(deck.error ?? "-") actions \(actions)")
        }
        func undone(_ name: String, _ before: CueLoops, _ layout: [Double]) {
            deck.undo()
            check(name + ", one undo", deck.loops == before && self.layout == layout && song.loops.same(before))
        }
    }
    static func near(_ a: Double?, _ b: Double, _ far: Double = 0.0005) -> Bool { a.map { abs($0 - b) < far } == true }

    static let led = false

    @MainActor static func saving(_ f: Fixture) throws {
        let c = try Case(f, "1004"), deck = c.deck
        let empty = deck.loops, plain = c.layout
        c.check("the plain song has its usual protection", deck.guarded != led && empty.isEmpty)
        deck.seek(40)
        deck.loop(8)
        deck.trigger("A")
        deck.release("A")
        c.check("an empty pad saves the running loop", deck.hot["A"] == 40 && deck.loops.hot["A"] == .init(end: 44, beats: 8) && c.song.cueLoops == deck.loops && deck.loopRange != nil && !deck.playing)
        c.check("no other cue moves", deck.hot["C"] == 32 && deck.memory == [0, 32] && deck.first == 0 && deck.bpm == 120 && deck.guarded)
        c.undone("a saved loop", empty, plain)
        deck.addMemory()
        c.check("the memory button saves a memory loop", deck.memory == [0, 32, 40] && deck.loops.memory == [.init(at: 40, end: 44, beats: 8)] && c.song.loops.same(deck.loops))
        c.undone("a memory loop", empty, plain)
        c.check("undo leaves the loop running", deck.loopRange == 40..<44)
        deck.toggleLoop()
        deck.seek(32)
        deck.loop(16)
        deck.trigger("C")
        deck.release("C")
        c.check("a press on a plain cue stores nothing", deck.loops == empty && deck.position == 32 && deck.loopRange == 32..<40)
        deck.setHot("C")
        c.check("a cue at the start of the loop becomes the loop", deck.hot["C"] == 32 && deck.loops.hot["C"] == .init(end: 40, beats: 16) && c.layout == plain)
        let one = deck.loops
        deck.resizeLoop(0.5)
        deck.trigger("C")
        deck.release("C")
        c.check("its pad plays the stored length again", deck.loops == one && deck.loopBeats == 16 && deck.loopRange == 32..<40)
        deck.resizeLoop(0.5)
        c.check("halving changes only the running loop", deck.loops == one && deck.loopRange == 32..<36)
        deck.setHot("C")
        c.check("until it is saved", deck.loops.hot["C"] == .init(end: 36, beats: 8) && c.layout == plain)
        c.check("no action reads as a cue correction", !c.actions.contains { $0.hasPrefix("Set ") || $0.hasPrefix("Reassign ") } && c.lib.settled("1004").isEmpty)
        deck.toggleLoop()
        c.check("the deck keeps the size the user had", deck.loopRange == nil && deck.loopBeats == 8)
        for n in 0..<8 { deck.seek(50 + Double(n)); deck.addMemory() }
        deck.seek(70)
        deck.loop(4)
        deck.addMemory()
        c.check("ten memories stay the limit", deck.memory.count == 10 && deck.error != nil && deck.loops.memory.isEmpty)
    }

    @MainActor static func editing(_ f: Fixture) throws {
        let c = try Case(f, "1007"), deck = c.deck, start = deck.loops, plain = c.layout
        deck.scaleLoop(.pad("C"), 0.5)
        c.check("a stored loop gets shorter", deck.loops.hot["C"] == .init(end: 40, beats: 16) && deck.loops.active == start.active && c.song.loops.same(deck.loops))
        c.undone("a new length", start, plain)
        deck.seek(32)
        deck.trigger("C")
        deck.release("C")
        deck.scaleLoop(.pad("C"), 0.5)
        c.check("the running loop follows the pop-up", deck.loopRange == 32..<40 && deck.loopBeats == 16)
        deck.undo()
        deck.toggleLoop()
        deck.setActive(.pad("C"), true)
        c.check("a pad loop becomes the active loop", deck.loops.active == .init(at: 32, end: 48, beats: 32) && deck.isActive(.pad("C")) && !deck.isActive(.pad("D")))
        deck.scaleLoop(.pad("C"), 2)
        c.check("the active loop follows its length", deck.loops.active == .init(at: 32, end: 64, beats: 64))
        deck.undo()
        deck.dropLoop(.pad("C"))
        c.check("removing the loop keeps the cue and ends the active loop", deck.hot["C"] == 32 && deck.loops.hot.isEmpty && deck.loops.active == nil && c.layout == plain)
        deck.undo()
        c.check("undo brings both back", deck.loops.hot["C"]?.beats == 32 && deck.loops.active?.at == 32)
        c.undone("an active loop", start, plain)
        c.check("a cue on the active loop shows it", deck.called(.pad("D"))?.home == .active && deck.padLoop("D")?.active == true)
        deck.scaleLoop(.active, 0.5)
        c.check("the active loop alone gets shorter", deck.loops.active == .init(at: 64, end: 72, beats: 16) && deck.loops.memory == start.memory)
        c.undone("its length", start, plain)
        deck.setActive(.active, false)
        c.check("the active loop is cleared alone", deck.loops.active == nil && deck.loops.memory == start.memory && deck.loops.hot == start.hot)
        c.undone("clearing it", start, plain)
        deck.scaleLoop(.memory(64), 2)
        c.check("a free loop keeps its exact length", deck.loops.memory == [.init(at: 64, end: 67, beats: 0)] && deck.called(.memory(64))?.mark.size.long == "3 s")
        c.undone("a free length", start, plain)
        deck.seek(64)
        deck.removeMemory()
        c.check("a memory cue goes with its loop", deck.memory == [0, 32] && deck.loops.memory.isEmpty && deck.loops.active == start.active && deck.hot["D"] == 64)
        c.undone("that", start, plain)
        c.check("each step has its own name", !c.actions.contains { $0.hasPrefix("Set ") || $0.hasPrefix("Reassign ") } && Set(c.actions).isSuperset(of: ["Loop C", "Active loop C", "Loop off C", "Active loop", "Active loop off", "Memory loop"]))
        let first = CueDifference(c.lib.original["1007"]!, c.song).layout
        c.check("and all is as it was", first.isEmpty && c.song.cueLoops == nil)
    }

    @MainActor static func guarded(_ f: Fixture) throws {
        let c = try Case(f, "1008"), deck = c.deck, start = deck.loops, plain = c.layout
        deck.seek(10)
        deck.setHot("B")
        c.check("a new cue on a protected song moves nothing", deck.hot == ["B": 10, "C": 32, "D": 64] && deck.memory == [0, 32, 64] && deck.loops == start && deck.first == 0)
        c.undone("it", start, plain)
        deck.clear("D")
        c.check("a cleared cue touches only itself", deck.hot == ["C": 32] && deck.memory == [0, 32, 64] && deck.loops == start)
        deck.undo()
        deck.seek(32.2)
        deck.setDownbeat()
        c.check("a new downbeat moves cues and loops together", near(deck.first.remainder(dividingBy: 2), 0.2) && near(deck.hot["C"], 32.2) && near(deck.hot["D"], 64.2) && near(deck.loops.hot["C"]?.end, 48.2)
            && near(deck.loops.memory.first?.at, 64.2) && near(deck.loops.memory.first?.end, 65.7) && near(deck.loops.active?.at, 64.2) && deck.memory.count == 3)
        c.undone("a downbeat", start, plain)
        deck.changeBPM(0.5)
        let pace = 120 / 120.5
        c.check("a new tempo scales them together", near(deck.hot["C"], 32 * pace) && near(deck.memory.last, 64 * pace) && near(deck.loops.hot["C"]?.end, 48 * pace) && near(deck.loops.active?.end, 80 * pace)
            && deck.loops.hot["C"]?.beats == 32 && near((deck.loops.memory.first.map { $0.end - $0.at }), 1.5 * pace, 0.001))
        c.undone("a tempo", start, plain)
        c.lib.patchInfo(ids: ["1008"]) { $0.bpm = 121 }
        let low = 120.0 / 121
        c.check("a tempo from the list does the same", near(c.song.hot["C"], 32 * low) && c.song.hot.count == 2 && c.song.memory.count == 3 && near(c.song.loops.hot["C"]?.end, 48 * low) && near(c.song.loops.active?.at, 64 * low))
        let open = try Case(f, "1005")
        open.deck.nudgeGrid(0.01)
        open.check("a song without loops moves its grid and cues together", open.deck.guarded != led && near(open.deck.hot["C"], 32.01) && open.deck.loops.isEmpty)
    }

    @MainActor static func lettered(_ f: Fixture) throws {
        func cue(_ kind: Int, _ at: Int, _ name: String) -> [String: Any] { raw(kind, at, 0, 0).merging(["comment": name]) { $1 } }
        for (id, name) in [("1009", "C"), ("1010", "Drop")] {
            f.change(id, ["protected": true, "hot": ["A": 0, "C": 32, "E": 96], "memory": [0, 32, 96],
                          "rawCues": [cue(1, 0, "A"), cue(0, 0, "A"), cue(3, 32000, name), cue(0, 32000, name), cue(6, 96000, "E"), cue(0, 96000, "")]])
        }
        f.change("1011", ["protected": true, "hot": ["A": 0, "C": 31.5, "E": 96], "memory": [0, 32, 96],
                          "rawCues": [cue(1, 0, "A"), cue(0, 0, "A"), cue(3, 31500, "C"), cue(0, 32000, "C"), cue(6, 96000, "E"), cue(0, 96000, "")]])
        try f.write()
        let half = try Case(f, "1011")
        half.deck.seek(31.5)
        half.deck.setHot("C")
        half.check("the same C once more brings the rest along", near(half.deck.hot["C"], 31.5) && half.deck.hot["B"] == nil && (!led || half.deck.hot["A"] == nil) && (led ? [15.5, 31.5, 96] : [0, 32, 96]).allSatisfy { at in half.deck.memory.contains { near($0, at) } })
        let plain = try Case(f, "1009"), named = try Case(f, "1010")
        plain.check("names that are only letters add no protection", !plain.song.guarded && plain.deck.guarded != led && plain.song.protected && named.song.guarded && named.deck.guarded)
        for c in [plain, named] {
            c.deck.seek(31.5)
            c.deck.setHot("C")
            c.check("a corrected C takes its memory cue along", near(c.deck.hot["C"], 31.5) && c.deck.memory.contains { near($0, 31.5) })
            c.check("and it is saved", near(c.song.hot["C"], 31.5) && c.song.memory == c.deck.memory && c.song.protected)
        }
        plain.check("and the part before it", plain.deck.hot["B"] == nil && led == (plain.deck.hot["A"] == nil) && led == plain.deck.memory.contains { near($0, 15.5) } && near(plain.deck.hot["E"], 96))
        named.check("in a song with real names nothing else moves", named.deck.hot["E"] == 96 && named.deck.memory == [0, 31.5, 96])
        named.deck.undo()
        named.check("one step takes both back", named.deck.hot["C"] == 32 && named.deck.memory == [0, 32, 96])
        named.deck.seek(96)
        named.deck.setHot("C")
        named.check("where another memory cue stands, both stay", named.deck.hot["C"] == 96 && named.deck.memory == [0, 32, 96])
    }

    @MainActor static func playing(_ f: Fixture) throws {
        f.change("1006", ["protected": true])
        try f.write()
        let c = try Case(f, "1006"), deck = c.deck
        deck.seek(10)
        deck.setHot("A")
        deck.seek(40)
        deck.loop(2)
        deck.setHot("B")
        deck.toggleLoop()
        deck.seek(60)
        deck.loop(4)
        deck.addMemory()
        deck.setActive(.memory(60), true)
        deck.toggleLoop()
        deck.resizeLoop(4)
        let kept = deck.loops
        func still() -> Bool {
            guard let range = deck.loopRange else { return false }
            for _ in 0..<12 { c.run(0.1); if deck.position < range.lowerBound - 0.03 || deck.position > range.upperBound + 0.03 { return false } }
            return deck.loopRange == range
        }
        deck.seek(59.2)
        deck.playPause()
        c.run(0.4)
        c.check("not yet in the active loop", deck.playing && deck.loopRange == nil)
        c.run(1.2)
        c.check("playback runs into the active loop", deck.loopRange == 60..<62 && still() && deck.loopBeats == 4 && deck.loopHome == .active)
        deck.toggleLoop()
        c.run(0.1)
        c.check("the button leaves it", deck.loopRange == nil && deck.loopBeats == 16)
        c.run(2.2)
        c.check("and it is not caught again", deck.loopRange == nil && deck.position > 62.02)
        deck.toggleLoop()
        c.run(0.7)
        c.check("the same button goes back to it", deck.loopRange == 60..<62 && still())
        deck.toggleLoop()
        deck.seek(61)
        c.run(1.4)
        c.check("a jump into the middle does not loop", deck.loopRange == nil && deck.position > 62)
        deck.seek(40.2)
        deck.trigger("B")
        c.run(0.9)
        c.check("a loop pad jumps and loops", deck.loopRange == 40..<41 && still() && deck.padLoop("B")?.running == true && deck.queued == nil)
        deck.resizeLoop(2)
        deck.trigger("B")
        c.run(1.1)
        c.check("the pad of the running loop starts it again", deck.loopRange == 40..<41 && deck.position < 41.02)
        deck.trigger("A")
        c.run(1.1)
        c.check("a plain cue outside the loop leaves it", deck.loopRange == nil && deck.position > 10 && deck.position < 13)
        deck.reloop()
        c.run(0.7)
        c.check("reloop comes back from anywhere", deck.loopRange == 40..<41 && still())
        deck.toggleLoop()
        deck.seek(20)
        c.run(0.1)
        deck.toggleLoop()
        c.run(0.1)
        c.check("far away the button makes a new loop", deck.loopRange.map { near($0.lowerBound, 20, 0.6) && $0.upperBound - $0.lowerBound == 8 } == true)
        deck.toggleLoop()
        deck.resizeLoop(0.25)
        deck.toggleLoop()
        c.check("a new size starts a new loop", deck.runningLoop?.beats == 4 && deck.loopHome == nil)
        deck.toggleLoop()
        deck.resizeLoop(4)
        deck.call(memory: 60)
        c.run(0.7)
        c.check("a memory loop loops when it is called", deck.loopRange == 60..<62 && still())
        deck.pause()
        deck.toggleLoop()
        deck.seek(5)
        deck.trigger("B")
        c.run(0.2)
        let held = deck.playing && deck.loopRange == 40..<41
        deck.release("B")
        c.check("a paused pad plays while it is held", held && !deck.playing && deck.position == 40)
        c.check("playing stores nothing", deck.loops == kept)
        deck.seek(59.2)
        deck.playPause()
        deck.loop(0.5)
        c.run(1.6)
        c.check("another loop keeps the active one out", deck.loopRange.map { $0.upperBound - $0.lowerBound } == 0.25 && deck.position < 60)
        deck.pause()
    }
}
