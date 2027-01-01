import AppKit
import SwiftUI
import StudioKit

private final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var answers = [String: FoundKey?](), wait = 0.0, asked = [String]()
    func set(_ path: String, _ key: FoundKey?) { lock.withLock { answers[path] = .some(key) } }
    func slow(_ seconds: Double) { lock.withLock { wait = seconds } }
    var log: [String] { lock.withLock { asked } }
    func find(_ path: String) -> FoundKey? {
        let (answer, pause) = lock.withLock { asked.append(path); return (answers[path] ?? nil, wait) }
        if pause > 0 { Thread.sleep(forTimeInterval: pause) }
        return answer
    }
}

@main struct KeyFind {
    static func wav(_ url: URL, _ tones: [Double], seconds: Int = 12) throws {
        let rate = 44100.0
        var data = Data()
        func put<T: FixedWidthInteger>(_ v: T) { withUnsafeBytes(of: v.littleEndian) { data.append(contentsOf: $0) } }
        let count = Int(rate) * seconds
        data.append(contentsOf: "RIFF".utf8); put(UInt32(36 + count * 2)); data.append(contentsOf: "WAVEfmt ".utf8)
        put(UInt32(16)); put(UInt16(1)); put(UInt16(1)); put(UInt32(rate)); put(UInt32(rate) * 2); put(UInt16(2)); put(UInt16(16))
        data.append(contentsOf: "data".utf8); put(UInt32(count * 2))
        for n in 0..<count {
            var x = 0.0
            for (i, note) in tones.enumerated() { x += sin(2 * .pi * 440 * pow(2, (note - 69) / 12) * Double(n) / rate) * (i == 0 ? 0.3 : 0.12) }
            put(Int16(x * 20000))
        }
        try data.write(to: url)
    }

    @MainActor static func says(_ word: String, _ element: Any, _ depth: Int = 0) -> Bool {
        guard depth < 80, let o = element as? NSObject else { return false }
        func read(_ name: String) -> Any? {
            let s = NSSelectorFromString(name)
            return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() : nil
        }
        return read("accessibilityLabel") as? String == word || read("accessibilityValue") as? String == word
            || (read("accessibilityChildren") as? [Any] ?? []).contains { says(word, $0, depth + 1) }
    }

    @MainActor static func main() async throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        defer { UserDefaults.standard.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!
        let f = try Fixture(60)
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent("nu-keyfind-\(getpid())")
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: temp) }
        let chord = temp.appendingPathComponent("chord.wav"), hush = temp.appendingPathComponent("hush.wav")
        try wav(chord, [33, 57, 60, 64, 69])
        try wav(hush, [])
        f.change("1000", ["key": "", "path": chord.path])
        f.change("1001", ["key": "3B", "path": chord.path])
        f.change("1002", ["key": "", "path": hush.path])
        for n in 3..<60 { f.change("\(1000 + n)", ["key": n % 9 == 0 ? "" : "5A", "path": temp.appendingPathComponent("made-\(n).aiff").path]) }
        try f.write()
        let lib = try f.library()
        lib.choose("all")
        func wait(_ seconds: Double = 8, _ done: () -> Bool) async -> Bool {
            let end = Date(timeIntervalSinceNow: seconds)
            while !done(), Date() < end { try? await Task.sleep(nanoseconds: 4_000_000) }
            return done()
        }

        if let absent = AnalysisEngine.absent {
            let real = KeyFinder()
            real.start(["1000"], in: lib)
            f.check("without the engine it says so", !real.running && lib.message == absent && lib.tracks["1000"]?.key == "", lib.message)
            real.fill(["1000"], in: lib)
            f.check("and fills nothing", !real.running && Analyses.shared.blocked(["1000"], in: lib) == absent)
        } else {
            let heard = FoundKey.find(chord.path)
            f.check("a chord of A minor is heard", heard?.key == "8A" && heard?.name == "Am", "\(String(describing: heard))")
            f.check("silence has no key", FoundKey.find(hush.path)?.key == "")
            f.check("a missing file is told", FoundKey.find("/nowhere.aiff") == nil)

            let real = KeyFinder()
            real.start(["1000"], in: lib)
            f.check("runs beside the app", real.running)
            f.check("a song without a key gets one", await wait { !real.running } && lib.tracks["1000"]?.key == "8A", lib.tracks["1000"]?.key ?? "")
            f.check("as one edit", lib.history.count == 1 && lib.history[0].name == "Key analyzed", lib.history.last?.action ?? "")
            f.check("and says so", lib.message == "New key. ⌘Z undoes it.", lib.message)
            f.check("undo takes it away", lib.undoBrowserEdit() && lib.tracks["1000"]?.key == "")
            real.start(["1002"], in: lib)
            _ = await wait { !real.running }
            f.check("silence changes nothing", lib.tracks["1002"]?.key == "" && lib.message == "This track has no clear key.", lib.message)
        }

        let gate = Gate(), keys = KeyFinder(find: gate.find)
        func path(_ id: String) -> String { lib.tracks[id]!.path }
        func answer(_ id: String, _ key: String, _ sure: Double, _ unsure: Bool) { gate.set(path(id), FoundKey(key: key, name: "", sure: sure, unsure: unsure)) }
        answer("1003", "9A", 0.4, true)
        answer("1004", "5A", 0.9, false)
        answer("1005", "7A", 0.9, false)
        answer("1009", "11A", 0.9, false)
        keys.fill(["1003", "1004", "1009"], in: lib)
        _ = await wait { !keys.running }
        f.check("Analyze Track only fills a missing key", gate.log == [path("1009")] && lib.tracks["1009"]?.key == "11A" && lib.tracks["1003"]?.key == "5A", "\(gate.log.count)")
        UserDefaults.standard.set(false, forKey: AnalysisSettings.key)
        keys.fill(["1018"], in: lib)
        f.check("and nothing when Key is off", !keys.running)
        UserDefaults.standard.removeObject(forKey: AnalysisSettings.key)

        let depth = lib.undoDepth
        keys.start(["1003", "1004", "1005", "1006", "1003"], in: lib)
        f.check("no doubles", keys.total == 4)
        _ = await wait { !keys.running }
        f.check("asked for, an existing key changes", lib.tracks["1003"]?.key == "9A" && lib.tracks["1005"]?.key == "7A" && lib.tracks["1004"]?.key == "5A")
        f.check("the outcome in one line", lib.message == "2 of 4 keys changed. ⌘Z undoes it. 1 track without a key.", lib.message)
        f.check("unsure is known", keys.unsure(lib.tracks["1003"]!, in: lib) && !keys.unsure(lib.tracks["1005"]!, in: lib) && !keys.unsure(lib.tracks["1004"]!, in: lib))
        f.check("one step to undo", lib.undoDepth == depth + 1 && lib.undoBrowserEdit() && lib.tracks["1003"]?.key == "5A" && lib.tracks["1005"]?.key == "5A")
        f.check("the old key is not unsure", !keys.unsure(lib.tracks["1003"]!, in: lib))
        keys.start(["1003"], in: lib)
        _ = await wait { !keys.running }
        lib.patchInfo(id: "1003") { $0.key = "10A" }
        f.check("a key set by hand is sure", !keys.unsure(lib.tracks["1003"]!, in: lib) && lib.history.last?.action == "Key")
        f.check("undo brings the found key back", lib.undoBrowserEdit() && lib.tracks["1003"]?.key == "9A" && keys.unsure(lib.tracks["1003"]!, in: lib))
        lib.setKeys([("1003", "9A", "Key")])
        f.check("agreeing with it makes it sure", !keys.unsure(lib.tracks["1003"]!, in: lib) && lib.undoDepth == depth + 1)

        func plan(_ first: Double) -> CuePlan { CuePlan(bpm: 120, first: first, hot: ["A": first], memory: [first], pinkHot: [], pinkMemory: []) }
        let steps = lib.undoDepth
        for id in ["1018", "1027", "1036", "1045"] { answer(id, "4A", 0.9, false) }
        let clean = ["1018", "1027", "1036"].map { lib.tracks[$0]! }
        keys.fill(["1018", "1027"], in: lib)
        _ = await wait { !keys.running }
        f.check("two filled keys", lib.tracks["1018"]?.key == "4A" && lib.tracks["1027"]?.key == "4A" && lib.undoDepth == steps + 1)
        lib.applyCues([("1018", plan(1))], action: "Analyze")
        f.check("the cues of the same request join their key", lib.undoDepth == steps + 2 && lib.undoBrowserEdit() && lib.tracks["1018"]! == clean[0] && lib.tracks["1027"]?.key == "4A")
        lib.applyCues([("1027", plan(1))], action: "Analyze")
        f.check("no empty step is left", lib.undoDepth == steps + 1 && lib.undoBrowserEdit() && lib.tracks["1027"]! == clean[1] && lib.undoDepth == steps)
        gate.slow(0.2)
        keys.fill(["1036"], in: lib)
        lib.applyCues([("1036", plan(2))], action: "Analyze")
        lib.patchInfo(id: "1036") { $0.rating = 4 }
        _ = await wait { !keys.running }
        f.check("a late key joins the cues", lib.tracks["1036"]?.key == "4A" && lib.undoDepth == steps + 2)
        f.check("and never takes the last edit's place", lib.undoBrowserEdit() && lib.tracks["1036"]?.rating == clean[2].rating && lib.tracks["1036"]?.key == "4A" && lib.undoBrowserEdit() && lib.tracks["1036"]! == clean[2])
        gate.slow(0)
        keys.start(["1045"], in: lib)
        _ = await wait { !keys.running }
        lib.applyCues([("1045", plan(1))], action: "Analyze")
        f.check("a key asked for is its own step", lib.undoDepth == steps + 2 && lib.undoBrowserEdit() && lib.tracks["1045"]?.key == "4A" && lib.undoBrowserEdit() && lib.tracks["1045"]?.key == "")

        lib.units[0].pause()
        lib.load("1007", to: 1)
        answer("1007", "2A", 0.9, false)
        lib.sort = "Key"
        keys.start(["1007"], in: lib)
        _ = await wait { !keys.running }
        f.check("the deck follows at once", lib.units[0].id != "1007" || lib.units[0].key == "2A", "\(lib.units[0].id) \(lib.units[0].key)")
        lib.sort = "Order"

        gate.slow(0.05)
        for n in 10..<60 { answer("\(1000 + n)", "6A", 0.9, false) }
        var ticks = 0
        keys.changed = { ticks += 1 }
        let many = (10..<60).map { "\(1000 + $0)" }, before = lib.history.count, deep = lib.undoDepth
        keys.start(many, in: lib)
        var state = AnalysisState()
        keys.place(&state)
        f.check("a short run shows nothing", state.empty)
        _ = await wait { keys.shown }
        keys.place(&state)
        f.check("a long run shows its place", state.running && state.total == 50 && state.finished > 0 && state.progress > 0, state.spoken)
        _ = await wait { !keys.running }
        let dates = Set(lib.history[before...].map(\.date))
        f.check("many songs are one step and one row", lib.history.count == before + 50 && dates.count == 1 && lib.undoDepth == deep + 1 && ticks > 5, "\(lib.history.count - before) \(dates.count) \(ticks)")
        f.check("undone together", lib.undoBrowserEdit() && many.allSatisfy { lib.tracks[$0]?.key != "6A" })
        keys.start(many, in: lib)
        _ = await wait { keys.finished > 4 }
        keys.cancel()
        try await Task.sleep(nanoseconds: 100_000_000)
        let left = gate.log.count
        try await Task.sleep(nanoseconds: 300_000_000)
        f.check("cancel stops it", !keys.running && gate.log.count == left && keys.total == 0)
        gate.slow(0)

        func shot(_ view: NSView, _ name: String) {
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width * 2), pixelsHigh: Int(view.bounds.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = view.bounds.size
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        }
        let shared = Analyses.shared.keys
        lib.setKeys([("1004", "11A", FoundKey.doubtful)])
        for (name, id) in [("info-unsure", "1004"), ("info-sure", "1005")] {
            lib.selected = id
            let stand = Stand(TrackInspector(lib: lib), NSSize(width: 268, height: 520))
            stand.pump(0.3)
            f.check("\(name) in Track info", says("Unsure", stand.rig.root) == (id == "1004") && shared.unsure(lib.tracks[id]!, in: lib) == (id == "1004"))
            f.check("\(name) keeps the BPM", says("120", stand.rig.root))
            shot(stand.rig.root, name)
        }
        for (name, width) in [("settings", 703.0)] {
            let stand = Stand(ScrollView { VStack(alignment: .leading, spacing: 10) { SettingsAnalysis(lib: lib) }.padding(28) }.font(Theme.text(14)).buttonStyle(.plain).foregroundStyle(Theme.ink).background(.black), NSSize(width: width, height: 620))
            stand.pump(0.5)
            shot(stand.rig.root, name)
            if let absent = AnalysisEngine.absent {
                f.check("\(name) says so", stand.find("Key") == nil && stand.find("Analyze key") == nil && says(absent + " · Beatgrids, keys and cues from Rekordbox used as is", stand.rig.root))
            } else {
                f.check("\(name) has the Key row", stand.find("Key") != nil && stand.find("Analyze key") != nil && says("7 tracks without key", stand.rig.root))
            }
        }
        f.finish()
    }
}
