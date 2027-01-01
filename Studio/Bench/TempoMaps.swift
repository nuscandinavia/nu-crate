import AppKit
import AVFoundation
import SwiftUI
import StudioKit

@MainActor final class TempoRig {
    static let rate = 44_100.0
    var decks = [Deck]()

    func run(_ seconds: Double, _ look: () -> Void = {}) {
        for _ in 0..<Int((seconds * Self.rate / 512).rounded()) {
            _ = StudioRack.shared.render(512, block: 512)
            for deck in decks where deck.moving { deck.tick(host: StudioRack.host) }
            look()
        }
    }
    static func played(_ first: Double, _ until: Double, _ bpm: (Double) -> Double) -> [Double] {
        var out = [Double](), at = first
        while at < until {
            out.append(at)
            at += 60 / bpm(Double(out.count - 1))
        }
        return out
    }
}

@main struct TempoMaps {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        StudioRack.stepping = true
        StudioFrames.shared.watched = false
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        UserDefaults.standard.setVolatileDomain([EQMode.key: "EQ"], forName: UserDefaults.argumentDomain)
        let out = CommandLine.arguments.last!, home = try Fixture(4), rig = TempoRig()
        func check(_ name: String, _ ok: Bool, _ detail: String = "") { home.check(name, ok, detail) }
        let curves: [(String, String, (Double) -> Double)] = [
            ("2001", "Live Drummer", { 112 + 1.4 * sin($0 / 9) + 0.8 * cos($0 * 2 * .pi / 31) }), ("2002", "Slow Drift", { 118 + 6 * $0 / 180 }),
            ("2003", "One Jump", { $0 < 81 ? 104 : 111 }), ("2004", "Steady", { _ in 120 }),
        ]
        var beats = [String: [Double]]()
        for (n, (id, title, curve)) in curves.enumerated() {
            let own = TempoRig.played(0.35, 95, curve)
            beats[id] = own
            var track = home.track(id, n)
            let first = 60 / (own[1] - own[0])
            track.merge(["title": title, "path": try home.drums(id, 96, own), "anlz": try home.grid(id, own), "duration": 96, "bpm": (first * 100).rounded() / 100, "first": own[0],
                         "hot": ["A": own[16], "B": own[33]], "memory": [own[0], own[32], own[64]], "varies": 115]) { $1 }
            if id == "2004" { track["varies"] = nil }
            home.tracks.append(track)
        }
        home.tracks.append(home.track("2005", 0).merging(["varies": 121.5, "anlz": home.folder.appendingPathComponent("gone.DAT").path]) { $1 })
        home.lists.append(home.shelf("12", "Tempo", curves.map(\.0)))
        try home.write()
        let lib = try home.library()
        lib.setCount(2)
        rig.decks = lib.visible
        let a = lib.visible[0], b = lib.visible[1]
        for deck in lib.visible { deck.connect(lib.visible) }
        func ready() { home.wait(20) { [a, b].allSatisfy { !$0.loaded || $0.waveReady } } }
        func near(_ x: Double, _ y: Double, _ slack: Double = 0.0045) -> Bool { abs(x - y) <= slack }

        for (id, title, curve) in curves.dropLast() {
            lib.load(id, to: 1)
            ready()
            let own = beats[id]!
            guard let map = a.tempo else { check(title + ": has a map", false, ""); continue }
            check(title + ": has a map", a.varies && a.gridded)
            let lines = map.lines(from: 0, to: 94, step: 1)
            check(title + ": every line is on its beat", lines.count >= own.count - 3 && zip(lines, own).allSatisfy { near($0.at, $1) } && lines.first?.number == 0,
                  "\(lines.count) of \(own.count), \(zip(lines, own).map { abs($0.at - $1) }.max() ?? 9)")
            let countdown = MemoryCountdown.next(at: map.time(20.25), memory: [map.time(64)], beat: a.beat, tempo: map)
            check(title + ": the next cue is eleven bars away", countdown?.beats == 44 && countdown?.bars == 11)
            var worst = 0.0
            for n in stride(from: 4, to: own.count - 6, by: 7) where !(id == "2003" && (77...85).contains(n)) {
                a.seek(own[n] + 0.1)
                worst = max(worst, abs(a.reads - curve(Double(n))))
            }
            check(title + ": the BPM is the one at the playhead", worst < 0.45, "\(worst)")
            if !a.quantize { a.toggleQuantize() }
            for n in [21, 80, 120] {
                a.seek(own[n] + 0.07)
                a.loop(4)
                let range = a.loopRange ?? 0..<0
                check(title + ": a loop of 4 beats at \(n)", near(range.lowerBound, own[n]) && near(range.upperBound, own[n + 4]), "\(range) \(own[n]) \(own[n + 4])")
                a.resizeLoop(2)
                check(title + ": and of 8", near(a.loopRange?.upperBound ?? 0, own[n + 8]), "\(a.loopRange ?? 0..<0)")
                a.setLoop(nil)
            }
            a.seek(own[10])
            a.playPause()
            rig.run(1.03)
            let before = map.beat(a.current())
            a.jump(16)
            rig.run(0.2)
            check(title + ": a jump of 16 beats keeps the place in the bar", near(map.beat(a.current()) - before - 16, 0.2 / (60 / a.reads), 0.02), "\(map.beat(a.current()) - before)")
            a.pause()
            a.seek(own[40] + 0.12)
            check(title + ": a cue lands on the beat", { a.setHot("D"); return near(a.hot["D"] ?? 0, own[40]) }(), "\(a.hot["D"] ?? 0) \(own[40])")
            check(title + ": the grid itself stays", { let first = a.first; a.nudgeGrid(0.01); return a.first == first && a.error == Deck.severalTempos }())
            a.error = nil
        }

        func phase() -> Double { (a.beats(at: a.current()) - b.beats(at: b.current())).remainder(dividingBy: 1) }
        for (one, two) in [("2001", "2004"), ("2002", "2004"), ("2003", "2004"), ("2001", "2002"), ("2002", "2003")] {
            for leads in [1, 2] {
                lib.load(one, to: 1); lib.load(two, to: 2)
                ready()
                let names = (curves.first { $0.0 == one }!.1, curves.first { $0.0 == two }!.1), (leader, follower) = leads == 1 ? (a, b) : (b, a)
                leader.seek(8); follower.seek(5)
                leader.setMaster()
                leader.playPause()
                rig.run(0.3)
                if !follower.synced { follower.toggleSync() }
                follower.playPause()
                rig.run(3)
                var worst = 0.0, turn = 0.0, last = follower.player!.pace, off = 0.0
                rig.run(45) {
                    worst = max(worst, abs(phase()))
                    let pace = follower.player!.pace
                    turn = max(turn, abs(pace - last)); last = pace
                    off = max(off, abs(leader.reads * leader.rate - follower.reads * follower.rate))
                }
                let name = "\(leads == 1 ? names.1 : names.0) follows \(leads == 1 ? names.0 : names.1)"
                print("\(name): \((worst * 1000).rounded() / 1000) beat at most, \((turn * 1e5).rounded() / 1000)% a step, BPM apart \((off * 10).rounded() / 10)")
                let jumps = one == "2003" || two == "2003"
                check(name + " beat on beat", worst < (jumps ? 0.09 : 0.03), "\(worst)")
                check(name + " without a jump in speed", turn < 0.004, "\(turn)")
                check(name + " says it is in sync", follower.syncState == .locked, "\(follower.syncState)")
                if one == "2001", two == "2004", leads == 2 { try shots(lib, out, "sync") }
                leader.pause(); follower.pause()
                if follower.synced { follower.toggleSync() }
                follower.resetPitch()
            }
        }

        lib.load("2004", to: 1); lib.load("2004", to: 2)
        ready()
        a.setMaster(); a.playPause(); rig.run(0.2)
        print("Steady reload, sync before launch", b.synced)
        if !b.synced { b.toggleSync() }
        b.playPause(); rig.run(2)
        check("two steady songs stay with the old lock", a.tempo == nil && b.tempo == nil && b.synced && b.player?.chased == nil && b.syncState == .locked,
              "synced \(b.synced), chased \(b.player?.chased != nil), state \(b.syncState)")
        a.pause(); b.pause(); b.toggleSync()

        lib.load("2005", to: 1)
        ready()
        check("a map that cannot be read leaves the song without a grid", a.varies == false && !a.gridded && a.clock.countdown == nil)
        let position = a.position
        a.jump(8); a.loop(4); a.sync(to: b)
        check("an unreadable map cannot jump, loop or sync", a.position == position && a.loopRange == nil && !a.synced && a.error == "Beatgrid unavailable")
        a.error = nil
        try shots(lib, out, "unreadable")

        let own = beats["2002"]!, knots = stride(from: 0, to: own.count, by: 8).map { [Double($0), own[$0]] }
        lib.load("2004", to: 1)
        let song = lib.tracks["2004"]!
        var plan = CuePlan(bpm: 121, first: own[0], hot: song.hot, memory: song.memory, pinkHot: [], pinkMemory: [])
        plan.beats = knots
        let refused = lib.applyCues([("2004", plan)], action: "Analyze beatgrid")
        check("a grid of our own with several tempos arrives on the deck", refused.isEmpty && lib.tracks["2004"]!.beats?.count == knots.count && a.varies && near(a.tempo!.time(17), own[17]))
        check("and its cues stay", a.hot.count == 2 && a.hot["A"] == song.hot["A"])
        check("a second look does not replace it", !lib.applyCues([("2004", CuePlan(bpm: 120, first: 0.35, hot: [:], memory: [], pinkHot: [], pinkMemory: []))], action: "Analyze").isEmpty)
        let saved = try Library(data: home.folder, saves: false)
        check("the journal keeps every beat when the library opens again", saved.tracks["2004"]?.beats == knots)
        lib.undoBrowserEdit()
        check("Undo brings back the steady grid", lib.tracks["2004"]!.beats == nil && !a.varies && a.gridded && a.bpm == lib.tracks["2004"]!.bpm)

        lib.load("2001", to: 1); lib.load("2004", to: 2)
        ready()
        try shots(lib, out, "still")
        let panel = Rig(GridPanel(deck: a).padding(16).background(.black).preferredColorScheme(.dark), NSSize(width: 330, height: 510))
        try save(panel, out + "-grid.png")
        UserDefaults.standard.removePersistentDomain(forName: domain)
        home.finish()
    }

    struct Host: View {
        let decks: [Deck]
        @State var active = 1
        var body: some View { DeckPanel(decks: decks, active: $active).preferredColorScheme(.dark) }
    }
    @MainActor static func save(_ rig: Rig, _ path: String) throws {
        let end = Date().addingTimeInterval(0.6)
        while Date() < end {
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004))
            rig.root.layoutSubtreeIfNeeded()
            CATransaction.flush()
        }
        let rep = rig.root.bitmapImageRepForCachingDisplay(in: rig.root.bounds)!
        rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
        try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
        print("wrote \(path)")
    }
    @MainActor static func shots(_ lib: Library, _ out: String, _ name: String) throws {
        for width in [1480.0, 1120] {
            let height = DeckSizes(2, WaveShape(rawValue: UserDefaults.standard.string(forKey: WaveShape.key) ?? "") ?? .full).height
            try save(Rig(Host(decks: lib.visible), NSSize(width: width, height: height)), "\(out)-\(name)-\(Int(width)).png")
        }
    }
}
