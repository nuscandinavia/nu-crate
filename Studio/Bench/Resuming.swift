import AppKit
import StudioKit

@_silgen_name("nu_resume_save")
private func write(_ path: UnsafePointer<UInt8>?, _ count: Int, _ input: UnsafePointer<UInt8>?, _ length: Int) -> Bool

@main struct ResumeBench {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        if words.first == "play" { try play(URL(fileURLWithPath: words[1])) }
        if words.first == "write" { scribble(words[1]) }
        let f = try Fixture(12)
        f.change("1003", ["bpm": 90])
        f.change("1004", ["bpm": 126])
        try f.write()
        for part in [all, moments, others, set, killed, torn, cost] {
            Resume.pace = (4, 1.5)
            for number in Headphones.shared.cued { Headphones.shared.toggle(number) }
            try? FileManager.default.removeItem(at: file(f))
            try autoreleasepool { try part(f) }
        }
        try whole(f, URL(fileURLWithPath: words[0]))
        f.finish()
    }

    static func loaded(_ ids: [String]) {
        var all = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
        all["studio.loaded"] = ids
        UserDefaults.standard.setVolatileDomain(all, forName: UserDefaults.argumentDomain)
    }
    @MainActor static func file(_ f: Fixture) -> URL { f.folder.appendingPathComponent(Resume.file) }
    @MainActor static func number(_ f: Fixture) -> UInt64 {
        ((try? FileManager.default.attributesOfItem(atPath: file(f).path))?[.systemFileNumber] as? UInt64) ?? 0
    }
    @MainActor static func open(_ f: Fixture, _ ids: [String]? = nil) throws -> Library {
        if let ids { loaded(ids) }
        return try f.library()
    }
    @MainActor static func states(_ lib: Library) -> [DeckState] { lib.visible.map(DeckState.init) }
    @MainActor static func saved(_ f: Fixture) -> [[String: Any]] {
        ((try? JSONSerialization.jsonObject(with: f.file(Resume.file) ?? Data())) as? [String: Any])?["decks"] as? [[String: Any]] ?? []
    }
    static func far(_ a: DeckState, _ b: DeckState, _ slack: Double = 0) -> [String] {
        zip(Mirror(reflecting: a).children, Mirror(reflecting: b).children).compactMap { one, two in
            if let x = one.value as? Double, let y = two.value as? Double { return abs(x - y) <= (one.label == "at" ? slack : 0.0002) ? nil : "\(one.label!) \(x) \(y)" }
            return "\(one.value)" == "\(two.value)" ? nil : "\(one.label!) \(one.value) \(two.value)"
        }
    }

    @MainActor @discardableResult static func with<T>(_ f: Fixture, _ ids: [String]? = nil, _ body: (Library) throws -> T) throws -> T {
        if let ids { loaded(ids) }
        weak var last: Library?
        let out = try autoreleasepool {
            let lib = try f.library()
            last = lib
            defer { for deck in lib.units { deck.pause() } }
            return try body(lib)
        }
        f.wait(3) { last == nil }
        if last != nil { f.check("a closed library is let go", false) }
        return out
    }

    @MainActor static func all(_ f: Fixture) throws {
        Resume.pace = (0.1, 0.05)
        let names = ["1000", "1001", "1002", "1003"]
        var before = [DeckState](), left = Data()
        try with(f, Array(names.prefix(2))) { lib in
            lib.setCount(4)
            for n in [2, 3] { lib.load(names[n], to: n + 1) }
            let d = lib.units
            for deck in d { deck.connect(d) }
            for deck in d.suffix(2) where deck.syncOn { deck.toggleSync() }
            d[0].setMaster(); d[0].setTempo(1.03); d[0].seek(40.25)
            (d[0].trim, d[0].eq, d[0].filter, d[0].volume) = (3, StudioEQ(high: -6, mid: 1.5, low: -24), 0.3, 0.8)
            d[1].sync(to: d[0]); d[1].seek(32); d[1].loop(8)
            d[2].toggleKeyLock(); d[2].setTempo(0.97); d[2].seek(71.5); d[2].volume = 0.25
            d[3].setKey(semitones: 3); d[3].setFormants(false); d[3].toggleQuantize(); d[3].seek(10.123)
            d[0].setCrossfader(-0.4)
            Headphones.shared.toggle(2)
            d[0].playPause(); d[1].playPause()
            f.wait(1) { false }
            f.check("decks play before the crash", d[0].playing && d[1].playing && d[1].runningLoop != nil && d[1].synced && !d[2].synced && !d[3].synced && abs(d[0].rate - 1.03) < 1e-9,
                    "\(d.map(\.playing)) \(d.map(\.synced)) \(d.map(\.rate)) \(String(describing: d[1].runningLoop))")
            (left, before) = (f.file(Resume.file)!, states(lib))
        }
        try left.write(to: file(f))
        Headphones.shared.toggle(2)
        try with(f, names) { two in
            f.check("two decks open with two", two.visible.count == 2 && two.units[2].id.isEmpty && far(DeckState(two.units[0]), before[0], 0.4).isEmpty, "\(far(DeckState(two.units[0]), before[0], 0.4))")
        }
        try left.write(to: file(f))
        Headphones.shared.toggle(2)
        try with(f, names) { next in
            let found = Resume.open(f.folder, names)!
            next.setCount(4)
            Resume.bring(found, to: next.visible)
            for (n, state) in states(next).enumerated() {
                let apart = far(state, before[n], 0.4)
                f.check("deck \(n + 1) is as it was", apart.isEmpty, apart.joined(separator: ", "))
            }
            f.check("crossfader and headphones", next.units.allSatisfy { $0.crossfader == -0.4 } && Headphones.shared.cued == [2], "\(next.units[0].crossfader) \(Headphones.shared.cued)")
            f.check("nothing plays", next.units.allSatisfy { !$0.playing && !$0.moving })
            f.wait(0.5) { false }
            f.check("not a moment later either", next.units.allSatisfy { !$0.playing } && far(DeckState(next.units[0]), before[0], 0.4).isEmpty)
            let spot = next.units[0].position, loop = next.units[1].runningLoop
            next.units[0].playPause()
            f.wait(0.6) { false }
            f.check("Play goes on from there", next.units[0].playing && next.units[0].current() > spot + 0.2 && next.units[0].current() < spot + 1.2, "\(spot) \(next.units[0].current())")
            next.units[1].playPause()
            f.wait(5.5) { false }
            let inside = next.units[1].current()
            f.check("the loop still runs", loop != nil && inside >= loop!.at - 0.01 && inside <= loop!.end + 0.01, "\(inside)")
            next.units[0].setTempo(1.01)
            f.check("and sync still follows", abs(next.units[1].rate - 1.01) < 1e-6, "\(next.units[1].rate)")
        }
    }

    @MainActor static func moments(_ f: Fixture) throws {
        Resume.pace = (0.5, 30)
        try with(f, ["1000", "1001"]) { try steps(f, $0) }
    }
    @MainActor static func steps(_ f: Fixture, _ lib: Library) throws {
        let deck = lib.units[0]
        f.wait(0.3) { false }
        f.check("nothing is written at the start", f.file(Resume.file) == nil)
        lib.load("1005", to: 1)
        f.wait(1) { f.file(Resume.file) != nil }
        f.check("at once on load", saved(f).first?["id"] as? String == "1005")
        deck.seek(20)
        let first = number(f)
        deck.playPause()
        f.wait(1) { number(f) != first }
        f.check("at once on play", number(f) != first && (saved(f)[0]["at"] as? Double).map { $0 >= 20 && $0 < 20.5 } == true, "\(saved(f)[0]["at"] ?? "")")
        var seen = Set([number(f)])
        f.wait(2.6) { seen.insert(number(f)); return false }
        f.check("every few seconds while it plays", (4...7).contains(seen.count), "\(seen.count)")
        deck.pause()
        let stopped = deck.position
        f.wait(1) { (saved(f)[0]["at"] as? Double).map { abs($0 - stopped) < 1e-6 } == true }
        f.check("at once on stop, to the exact spot", (saved(f)[0]["at"] as? Double).map { abs($0 - stopped) < 1e-6 } == true, "\(saved(f)[0]["at"] ?? "") \(stopped)")
        Resume.pace = (0.1, 0.1)
        f.wait(0.5) { false }
        let last = number(f)
        f.wait(1.5) { false }
        f.check("nothing while nothing changes", number(f) == last)
        deck.volume = 0.4
        f.wait(1) { number(f) != last }
        f.check("a fader soon after", saved(f)[0]["volume"] as? Double == 0.4)
        Resume.pace = (30, 30)
        deck.volume = 0.7
        f.wait(0.1) { false }
        lib.resume!.finish()
        f.check("all of it on quit", saved(f)[0]["volume"] as? Double == 0.7)
    }

    @MainActor static func others(_ f: Fixture) throws {
        Resume.pace = (0.1, 0.05)
        let two = ["1000", "1001"], own = f.tracks
        let left = try with(f, two) { lib in
            for (deck, at) in zip(lib.visible, [50.0, 60]) { deck.seek(at); deck.volume = 0.3; deck.setTempo(1.05) }
            f.wait(0.5) { false }
            return f.file(Resume.file)!
        }
        func back(_ ids: [String], _ file: Data? = nil) throws -> [DeckState] {
            try (file ?? left).write(to: Self.file(f))
            return try with(f, ids) { states($0) }
        }
        try? FileManager.default.removeItem(at: file(f))
        let plain = try with(f, two) { states($0)[0] }
        f.change("1000", ["path": f.folder.appendingPathComponent("short.wav").path])
        try reel(f.folder.appendingPathComponent("short.wav"), 100)
        try f.write()
        let changed = try back(two)
        f.check("a changed song starts as today", changed[0].at == plain.at && changed[0].rate == 1 && changed[0].seconds == 100 && changed[1].at == 60, "\(changed[0].at)")
        f.tracks = own
        f.change("1000", ["path": f.folder.appendingPathComponent("gone.wav").path]); try f.write()
        let gone = try back(two)
        f.check("a song that is gone leaves its deck empty", gone[0].id.isEmpty && gone[1].at == 60 && gone[1].rate == 1.05, "\(gone.map(\.id))")
        f.tracks = own; try f.write()
        let newer = try back(["1006", "1001"])
        f.check("another song loaded by an older version wins", newer[0].id == "1006" && newer[0].rate == 1 && newer[1].at == 60)
        func aged(_ hours: Double) throws -> Data {
            var old = try JSONSerialization.jsonObject(with: left) as! [String: Any]
            old["at"] = Date().timeIntervalSince1970 - hours * 3600
            return try JSONSerialization.data(withJSONObject: old)
        }
        let late = try back(two, aged(6.01))[0]
        f.check("after six hours only the songs", late.id == "1000" && late.at == plain.at && late.rate == 1 && late.volume == 1)
        f.check("five hours are fine", try back(two, aged(5))[0].at == 50)
        let torn = try back(two, left.prefix(left.count / 2))
        let beside = try FileManager.default.contentsOfDirectory(atPath: f.folder.path).filter { $0.hasPrefix("resume.damaged-") }
        f.check("a damaged file starts as today and is kept", torn.map(\.id) == two && torn[0].rate == 1 && beside.count == 1, "\(beside)")
        for name in beside { try FileManager.default.removeItem(at: f.folder.appendingPathComponent(name)) }
    }
    static func reel(_ url: URL, _ seconds: Int) throws {
        let bytes = UInt32(seconds * 44_100 * 4)
        var head = Data("RIFF".utf8)
        func put<T: FixedWidthInteger>(_ n: T) { withUnsafeBytes(of: n.littleEndian) { head.append(contentsOf: $0) } }
        put(bytes + 36); head += Data("WAVEfmt ".utf8)
        put(UInt32(16)); put(UInt16(1)); put(UInt16(2)); put(UInt32(44_100)); put(UInt32(176_400)); put(UInt16(4)); put(UInt16(16))
        head += Data("data".utf8); put(bytes)
        try head.write(to: url)
        let file = try FileHandle(forWritingTo: url)
        try file.truncate(atOffset: UInt64(44 + bytes))
        try file.close()
    }

    @MainActor static func set(_ f: Fixture) throws {
        let log = f.folder.appendingPathComponent("plays.log"), now = Int(Date().timeIntervalSince1970)
        let saved = UserDefaults.standard, previous = saved.object(forKey: PlayRule.delay), fader = saved.object(forKey: PlayRule.fader)
        saved.set(1, forKey: PlayRule.delay)
        saved.set(true, forKey: PlayRule.fader)
        defer {
            try? FileManager.default.removeItem(at: log)
            saved.set(previous, forKey: PlayRule.delay)
            saved.set(fader, forKey: PlayRule.fader)
        }
        try "\(now - 90_000) 1010\n\(now - 600) 1000\n\(now - 300) 1001\n".write(to: log, atomically: true, encoding: .utf8)
        try with(f, ["1001", "1002"]) { lib in
            let a = lib.units[0], b = lib.units[1]
            a.volume = 1; b.volume = 0
            b.setCrossfaderEnabled(true); b.setCrossfader(0)
            f.wait(0.4) { false }
            a.playPause(); b.playPause()
            f.wait(1.3) { false }
            f.check("headphone listening stays out of Session and History", lib.played == ["1001"] && EarlierSets.running(log)?.ids == ["1000","1001"], "\(lib.played)")
            b.setCrossfader(-1); b.volume = 1
            f.wait(1.2) { false }
            f.check("the crossfader also keeps a closed channel out", !lib.playedSet.contains("1002"))
            b.setCrossfader(0)
            f.wait(0.6) { false }
            b.volume = 0
            f.wait(0.8) { false }
            f.check("closing the fader pauses the clock", !lib.playedSet.contains("1002"))
            a.pause(); b.volume = 1
            f.wait(0.8) { lib.playedSet.contains("1002") }
            f.check("only the remaining open seconds are needed", lib.played == ["1001", "1002"], "\(lib.played)")
            lib.resetPlayed(); b.volume = 0
            saved.set(false, forKey: PlayRule.fader)
            f.wait(1.4) { lib.playedSet.contains("1002") }
            f.check("headphones can count by choice", lib.played == ["1002"], "\(lib.played)")
        }
        let lines = try String(contentsOf: log, encoding: .utf8).split(separator: "\n").map { $0.split(separator: " ").map(String.init) }
        f.check("a song from before the crash counts once", lines.map { $0[1] } == ["1010", "1000", "1001", "1002"], "\(lines)")
        try with(f) { again in
            f.wait(3) { again.past.sets.count == 2 }
            f.check("and the set goes on as the same", again.past.sets.first?.tracks == ["1000", "1001", "1002"] && again.past.sets.first?.id == "nu-\(now - 600)", "\(again.past.sets.map(\.tracks))")
        }
    }

    @MainActor static func child(_ words: [String]) throws -> (Process, Pipe) {
        let run = Process(), pipe = Pipe()
        run.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        run.arguments = ["-studio.loaded", "(1000,1001)", "--preview"] + words
        run.standardOutput = pipe
        try run.run()
        return (run, pipe)
    }

    @MainActor static func play(_ folder: URL) throws -> Never {
        Resume.pace = (0.25, 0.1)
        let lib = try Library(data: folder, saves: true)
        lib.units[0].seek(30); lib.units[1].seek(50)
        for deck in lib.visible { deck.playPause() }
        while true {
            RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
            print(lib.units[0].current(), lib.units[1].current())
        }
    }

    @MainActor static func killed(_ f: Fixture) throws {
        var off = [Double](), wrong = [String]()
        for round in 0..<8 {
            try? FileManager.default.removeItem(at: file(f))
            let (run, pipe) = try child(["play", f.folder.path])
            var text = Data()
            let end = Date().addingTimeInterval(30)
            while f.file(Resume.file) == nil, run.isRunning, Date() < end { text += pipe.fileHandleForReading.availableData }
            let stop = Date().addingTimeInterval(0.6 + Double(round) * 0.13)
            while Date() < stop { text += pipe.fileHandleForReading.availableData }
            kill(run.processIdentifier, SIGKILL)
            run.waitUntilExit()
            text += pipe.fileHandleForReading.readDataToEndOfFile()
            let lines = String(decoding: text, as: UTF8.self).split(separator: "\n").map { $0.split(separator: " ").compactMap { Double($0) } }.filter { $0.count == 2 }
            guard let last = lines.dropLast().last else { wrong.append("round \(round) said nothing"); continue }
            try with(f, ["1000", "1001"]) { lib in
                for (n, deck) in lib.visible.enumerated() {
                    off.append(last[n] - deck.position)
                    if deck.playing || deck.id != "100\(n)" { wrong.append("round \(round) deck \(n + 1)") }
                }
            }
        }
        f.check("killed while it played, eight times", wrong.isEmpty && off.count == 16, "\(wrong)")
        f.check("back within one saving step", off.allSatisfy { $0 > -0.1 && $0 < 0.5 }, "\(off)")
        print("     seconds lost at a saving step of 0.25 s: most", String(format: "%.2f", off.max() ?? -1), "usual", String(format: "%.2f", off.sorted()[off.count / 2]))
    }

    static func scribble(_ path: String) -> Never {
        var path = path
        for n in 0... {
            let at = Double(n % 100), deck = #"{"id":"1000","seconds":120,"bpm":120,"at":\#(at),"cue":\#(at),"volume":\#(at / 100),"rate":1}"#
            let text = #"{"at":\#(Date().timeIntervalSince1970),"crossfader":0,"decks":[\#(Array(repeating: deck, count: 4).joined(separator: ","))]}"#
            _ = path.withUTF8 { path in Array(text.utf8).withUnsafeBufferPointer { write(path.baseAddress, path.count, $0.baseAddress, $0.count) } }
            if n == 0 { print("goes") }
        }
        exit(0)
    }

    @MainActor static func torn(_ f: Fixture) throws {
        var whole = 0, drafts = 0
        for round in 0..<60 {
            let (run, pipe) = try child(["write", file(f).path])
            _ = pipe.fileHandleForReading.availableData
            usleep(UInt32(1500 + round * 379 % 9000))
            kill(run.processIdentifier, SIGKILL)
            run.waitUntilExit()
            drafts += try FileManager.default.contentsOfDirectory(atPath: f.folder.path).filter { $0.hasPrefix(".resume.json-") }.count
            let found = Resume.open(f.folder, Array(repeating: "1000", count: 4))
            if let decks = found?.decks.compactMap({ $0 }), decks.count == 4, Set(decks.map(\.at)).count == 1, decks.allSatisfy({ abs($0.volume - $0.at / 100) < 1e-9 }) { whole += 1 }
        }
        let names = try FileManager.default.contentsOfDirectory(atPath: f.folder.path)
        f.check("killed in the middle of writing, sixty times", whole == 60 && drafts > 0, "\(whole) whole, \(drafts) drafts")
        f.check("nothing is left over", !names.contains { $0.hasPrefix(".resume") || $0.hasPrefix("resume.damaged") }, "\(names)")
        print("     drafts cut off", drafts)
    }

    @MainActor static func cost(_ f: Fixture) throws {
        let left = try with(f, ["1000", "1001"]) { lib in
            for (deck, at) in zip(lib.visible, [50.0, 60]) { deck.seek(at); deck.volume = 0.3; deck.setTempo(1.05) }
            lib.units[1].loop(8)
            lib.resume!.finish()
            return f.file(Resume.file)!
        }
        var bare = Stat(), full = Stat(), right = true
        for _ in 0..<15 {
            try? FileManager.default.removeItem(at: file(f))
            var from = now()
            try with(f) { bare.add(now() - from); right = right && $0.visible.allSatisfy(\.loaded) }
            try left.write(to: file(f))
            from = now()
            try with(f) { full.add(now() - from); right = right && $0.units[1].runningLoop != nil && $0.units[0].position == 50 }
        }
        print(String(format: "     library and two decks ready: %.2f ms without, %.2f ms with the last session", bare.at(0.5), full.at(0.5)))
        f.check("the decks are ready as fast", right && full.at(0.5) < bare.at(0.5) + 5)
        try with(f) { lib in
            Resume.pace = (0.02, 0.02)
            for deck in lib.visible { deck.playPause() }
            let c = cpu(), first = now()
            var seen = Set<UInt64>()
            f.wait(3) { seen.insert(number(f)); return false }
            let busy = Double(cpu() - c) / 1e6, passed = Double(now() - first) / 1e9
            Resume.pace = (1000, 1000)
            f.wait(0.2) { false }
            let quiet = cpu(), from = now()
            f.wait(3) { _ = number(f); return false }
            let rest = Double(cpu() - quiet) / 1e6 / (Double(now() - from) / 1e9)
            print(String(format: "     main thread: %.3f ms for each save, one every 4 s while a deck plays", max(0, busy / passed - rest) * passed / Double(max(1, seen.count))), "(\(seen.count) saves measured)", "file", left.count, "bytes")
        }
    }

    static func spent() -> Double {
        var info = rusage_info_v6(), base = mach_timebase_info()
        mach_timebase_info(&base)
        _ = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0) } }
        return Double(info.ri_user_time + info.ri_system_time) * Double(base.numer) / Double(base.denom) / 1e6
    }

    @MainActor static func whole(_ f: Fixture, _ snapshot: URL) throws {
        guard FileManager.default.fileExists(atPath: snapshot.appendingPathComponent("catalog.json").path) else { return }
        let data = f.folder.appendingPathComponent("whole")
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        for name in ["catalog.json", "catalog.source.json", "history.json", "sets.json"] { try FileManager.default.copyItem(at: snapshot.appendingPathComponent(name), to: data.appendingPathComponent(name)) }
        Resume.pace = (4, 1.5)
        func use<T>(_ saves: Bool = true, _ body: (Library) throws -> T) throws -> T {
            weak var last: Library?
            let out = try autoreleasepool {
                let lib = try Library(data: data, saves: saves)
                last = lib
                defer { for deck in lib.units { deck.pause() } }
                return try body(lib)
            }
            f.wait(10) { last == nil }
            precondition(last == nil)
            return out
        }
        loaded([])
        let songs = try use { lib in
            Array(lib.catalog.tracks.lazy.filter { !$0.protected && !$0.hot.isEmpty && $0.duration > 200 && $0.bpm > 120 && $0.bpm < 145 && access($0.path, R_OK) == 0 }.prefix(2).map(\.id))
        }
        guard songs.count == 2 else { return print("     no songs to read") }
        loaded(songs)
        let place = data.appendingPathComponent(Resume.file)
        func set(_ lib: Library) {
            for (deck, at) in zip(lib.visible, [90.0, 60]) { deck.seek(at); deck.volume = 0.6 }
            lib.units[0].setTempo(1.02); lib.units[1].sync(to: lib.units[0]); lib.units[1].loop(8)
        }
        let left = try use { lib in
            set(lib)
            lib.resume!.finish()
            return try Data(contentsOf: place)
        }
        var bare = Stat(), full = Stat(), right = true
        for _ in 0..<7 {
            try? FileManager.default.removeItem(at: place)
            var from = now()
            try use { bare.add(now() - from); right = right && $0.visible.allSatisfy(\.loaded) }
            try left.write(to: place)
            from = now()
            try use { full.add(now() - from); right = right && $0.units[1].runningLoop != nil }
        }
        print(String(format: "     whole library and two decks: %.0f ms without, %.0f ms with the last session", bare.at(0.5), full.at(0.5)))
        f.check("the whole library comes back as well", right)
        var main = [Stat(), Stat()], all = [Stat(), Stat()]
        try use(false) { lib in
            set(lib)
            for deck in lib.visible { deck.playPause() }
            f.wait(6) { false }
            for _ in 0..<4 {
                for n in 0...1 {
                    let resume = n == 1 ? Resume(lib) : nil
                    f.wait(0.5) { false }
                    let c = cpu(), a = spent(), from = now()
                    RunLoop.main.run(until: Date().addingTimeInterval(8.2))
                    let passed = Double(now() - from) / 1e9
                    main[n].v.append(Double(cpu() - c) / 1e6 / passed)
                    all[n].v.append((spent() - a) / passed)
                    withExtendedLifetime(resume) {}
                }
            }
        }
        print(String(format: "     two decks play: main thread %.2f then %.2f ms/s, app %.1f then %.1f ms/s", main[0].at(0.5), main[1].at(0.5), all[0].at(0.5), all[1].at(0.5)))
    }
}
