import AppKit
import SwiftUI
import StudioKit

@main struct CueNamesCheck {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let f = try Fixture(12)
        for id in ["1001", "1002", "1003", "1004"] {
            let song = f.folder.appendingPathComponent("\(id).wav")
            try tone(song, seed: UInt32(id)!)
            f.change(id, ["path": song.path, "duration": 16, "hot": ["C": 4, "E": 8], "memory": [0, 4, 8]])
        }
        try f.write()
        UsbKeep.apart = f.folder
        let first = files(try send(f, try f.library(), ["1001", "1002", "1003"], "NU FIRST"), "DAT")
        for id in ["1001", "1002", "1003"] {
            let own = first.first { holds($0, id + ".wav") }!
            f.change(id, ["anlz": own.path, "protected": true, "rawCues": cues()])
        }
        try f.write()
        try editing(f)
        try offline(f)
        try speed()
        f.finish()
    }

    static func cues(_ drop: String = "ZQ drop", _ out: String = "ZQ ユニ 🎛", _ start: String = "ZQ in", at c: Int = 4000) -> [[String: Any]] {
        [(3, c, drop), (6, 8000, out), (0, 0, start), (0, 4000, ""), (0, 8000, "ZQ out")].map { kind, at, name in
            ["kind": kind, "time_ms": at, "color_id": 0, "color_code": 0, "loop_numerator": 0, "loop_denominator": 0, "active_loop": false, "comment": name]
        }
    }

    static func tone(_ url: URL, seed: UInt32) throws {
        var data = Data(), state = seed &* 2_654_435_769 | 1
        let frames: UInt32 = 44_100 * 16
        func add<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: "RIFF".utf8); add(frames * 4 + 36); data.append(contentsOf: "WAVEfmt ".utf8)
        add(UInt32(16)); add(UInt16(1)); add(UInt16(2)); add(UInt32(44_100)); add(UInt32(176_400)); add(UInt16(4)); add(UInt16(16))
        data.append(contentsOf: "data".utf8); add(frames * 4)
        for i in 0..<frames {
            state ^= state << 13; state ^= state >> 17; state ^= state << 5
            let level: UInt32 = i % 22_050 < 2_000 ? 9_000 : 900
            let value = Int16(truncatingIfNeeded: Int32(state % (2 * level)) - Int32(level))
            add(value); add(value)
        }
        try data.write(to: url)
    }

    @MainActor static func names(_ lib: Library, _ id: String) -> [String: String]? {
        lib.named([lib.tracks[id]!])[0].cueNames.map { Dictionary($0.filter { !$0.name.isEmpty }.map { ("\($0.kind)@\($0.ms)", $0.name) }, uniquingKeysWith: { a, _ in a }) }
    }

    @MainActor static func editing(_ f: Fixture) throws {
        let lib = try f.library(), deck = lib.units[0]
        let all = ["3@4000": "ZQ drop", "6@8000": "ZQ ユニ 🎛", "0@0": "ZQ in", "0@8000": "ZQ out"]
        func now() -> [String: String]? { names(lib, "1001") }
        func but(_ gone: [String], _ new: [String: String] = [:]) -> [String: String] { all.filter { !gone.contains($0.key) }.merging(new) { $1 } }
        func check(_ name: String, _ wanted: [String: String]?) { f.check(name, now() == wanted, "\(now() ?? [:]) \(deck.hot) \(deck.memory) \(deck.error ?? "") \(lib.history.suffix(3).map(\.action))") }
        func set(_ letter: String, _ at: Double) { deck.seek(at); deck.setHot(letter) }
        lib.load("1001", to: 1)
        if deck.quantize { deck.toggleQuantize() }
        check("an unedited song asks for nothing", nil)
        set("C", 4.5)
        check("a moved hot cue keeps its name", but(["3@4000"], ["3@4500": "ZQ drop"]))
        deck.undo()
        deck.clear("C")
        check("a cleared cue takes its name along", but(["3@4000"]))
        set("C", 6)
        check("a new cue on the same letter starts without one", but(["3@4000"]))
        deck.undo(); deck.undo()
        f.check("undo brings the cue and the name back", now() ?? all == all && lib.tracks["1001"]!.hot == ["C": 4, "E": 8], "\(now() ?? [:]) \(deck.hot)")
        deck.reassign("C", to: "F")
        check("another letter keeps it", but(["3@4000"], ["7@4000": "ZQ drop"]))
        deck.nudgeGrid(0.012)
        check("and the grid takes all along", ["7@4012": "ZQ drop", "6@8012": "ZQ ユニ 🎛", "0@12": "ZQ in", "0@8012": "ZQ out"])
        deck.undo(); deck.undo()
        deck.seek(8); deck.removeMemory()
        check("a removed memory cue takes its name along", but(["0@8000"]))
        deck.seek(10); deck.addMemory()
        check("a new memory cue starts without one", but(["0@8000"]))
        deck.undo(); deck.undo()
        deck.turnBPM(2)
        check("twice the tempo keeps them", lib.tracks["1001"]!.bpm == 240 ? all : [:])
        deck.undo()
        deck.setHotColor("C", 22)
        check("another color keeps them", all)
        deck.undo()
        deck.seek(4); deck.loop(4)
        deck.setHot("C")
        f.check("a hot cue that becomes a loop keeps it", deck.loops.hot["C"] != nil && now()?["3@4000"] == "ZQ drop", "\(deck.loops) \(now() ?? [:])")
        deck.undo()
        f.check("and back", deck.loops.hot["C"] == nil && now()?["3@4000"] ?? "ZQ drop" == "ZQ drop")
        if deck.loopRange != nil { deck.toggleLoop() }
        set("C", 4.5)
        deck.clear("E")
        set("E", 9)
        let last = but(["3@4000", "6@8000"], ["3@4500": "ZQ drop"])
        check("several edits end right", last)
        let again = try f.library()
        f.check("a restart keeps them", names(again, "1001") == last)
        f.check("the journal holds no new field", f.file("changes.json")!.range(of: Data("cueNames".utf8)) == nil)

        func plan(_ lib: Library) throws -> [[String: Any]] { (try JSONSerialization.jsonObject(with: PublishRequest(lib).plan()!) as! [String: Any])["tracks"] as! [[String: Any]] }
        let made = try plan(lib), write = (made[0]["write"] as! [String: Any])["cues"] as! [String: Any]
        let sent = zip(write["now"] as! [[Any]], write["names"] as! [String]).map { "\($0[0])@\($0[1]) \($1)" }
        f.check("Publish offers the edited song only", made.count == 1 && made[0]["id"] as? String == "1001", "\(made)")
        f.check("Publish writes the names", sent == ["C@4500 ZQ drop", "E@9000 ", "M@0 ZQ in", "M@4500 ", "M@8000 ZQ out"], "\(sent)")

        let words = seen(lib, SidePanel(lib: lib), "1001") + seen(lib, ChangesPanel(lib: lib, timing: StudioTiming()), "1001") + seen(lib, BrowserTable(lib: lib), "1001")
            + seen(lib, DeckPanel(decks: [deck], active: .constant(1)), "1001") + TrackMenu(lib: lib, song: lib.tracks["1001"]!, ids: ["1001"]).build().items.flatMap { [$0.title, $0.toolTip ?? ""] }
        f.check("no name is on any screen, in a hint or for VoiceOver", words.count > 60 && !words.contains { $0.contains("ZQ") }, "\(words.count) \(words.filter { $0.contains("ZQ") })")
        lib.query = "ZQ"; lib.applyQuery()
        f.check("the search does not find one", lib.entries.isEmpty)
        lib.query = ""; lib.applyQuery()

        try sticks(f, lib)

        func adopt() throws {
            var next = try LibraryUpdate(LibrarySource.read(f.bytes())!, lib.history)
            next.compare(lib.tracks)
            precondition(lib.adopt(next))
        }
        f.change("1001", ["rawCues": cues("ZQ main")])
        f.change("1002", ["rawCues": cues("ZQ other")])
        try adopt()
        check("a name changed in Rekordbox wins", last.merging(["3@4500": "ZQ main"]) { $1 })
        f.check("and is no edit", lib.held.isEmpty && lib.tracks["1002"]!.rawCues?.first?.comment == "ZQ other" && lib.history.allSatisfy { $0.original.id == "1001" })
        f.check("and nothing for Publish", try plan(lib).count == 1)
        f.change("1001", ["hot": ["C": 4.5, "E": 9], "rawCues": cues("ZQ main", "", at: 4500).map { $0["kind"] as! Int == 6 ? $0.merging(["time_ms": 9000]) { $1 } : $0 }])
        try adopt()
        let rest = try plan(lib)
        f.check("after Publish the song is settled", now() == nil && rest.isEmpty, "\(now() ?? [:])")
        lib.load("1001", to: 1)
        if deck.quantize { deck.toggleQuantize() }
        deck.seek(12); deck.setHot("H")
        check("the next edit starts from Rekordbox", ["3@4500": "ZQ main", "0@0": "ZQ in", "0@8000": "ZQ out"])
    }

    @MainActor static func send(_ f: Fixture, _ lib: Library, _ ids: [String], _ name: String) throws -> URL {
        let stick = UsbVolume.real(f.folder).appendingPathComponent(name)
        try FileManager.default.createDirectory(at: stick, withIntermediateDirectories: true)
        let usb = UsbModel(lib, view: false)
        usb.player = PlayerSetup()
        let songs = ids.map { lib.tracks[$0]! }
        let job = ExportJob(destination: stick.path, categories: ["PLAYLIST"], sorts: ["BPM"], subColumn: "KEY", tracks: lib.named(songs), usbIdentity: nil,
                            lists: [Shelf(id: "77", name: "Names", parent: "root", order: 1, kind: 0, ids: ids, unavailable: false)], edited: usb.edited(songs))
        _ = try ExportTool.run([], job: job)
        return stick
    }

    static func files(_ stick: URL, _ kind: String) -> [URL] {
        FileManager.default.enumerator(at: stick, includingPropertiesForKeys: nil)!.compactMap { $0 as? URL }.filter { $0.pathExtension == kind }
    }

    static func holds(_ file: URL, _ name: String) -> Bool {
        (try? Data(contentsOf: file))?.range(of: name.data(using: .utf16BigEndian)!) != nil
    }

    @MainActor static func sticks(_ f: Fixture, _ lib: Library) throws {
        let stick = try send(f, lib, ["1001", "1002"], "NU NAMES")
        let found = files(stick, "EXT").map { file in ["ZQ drop", "ZQ ユニ 🎛", "ZQ in", "ZQ out"].filter { holds(file, $0) } }.sorted { $0.count < $1.count }
        f.check("a USB export carries the names", found == [["ZQ drop", "ZQ in", "ZQ out"], ["ZQ drop", "ZQ ユニ 🎛", "ZQ in", "ZQ out"]], "\(found)")
    }

    @MainActor static func offline(_ f: Fixture) throws {
        let lib = try f.library()
        let old = lib.tracks["1003"]!.layout
        let plan = CuePlan(bpm: old.bpm, first: old.first, hot: ["C": 6], memory: old.memory, pinkHot: old.pinkHot, pinkMemory: old.pinkMemory)
        f.check("an analysis leaves songs with named cues alone", lib.applyCues([("1003", plan)], action: "Analyze") == ["1003"])
        f.check("a plain song is analyzed as before", lib.applyCues([("1004", plan)], action: "Analyze") == [] && lib.named([lib.tracks["1004"]!])[0].cueNames == nil)
    }

    @MainActor static func speed() throws {
        let lib = try Library()
        let named = lib.catalog.tracks.filter { $0.rawCues?.contains { !$0.comment.isEmpty } == true }, all = lib.catalog.tracks.compactMap { lib.tracks[$0.id] }
        let start = CACurrentMediaTime()
        let out = lib.named(all)
        let took = (CACurrentMediaTime() - start) * 1000
        print("names of \(all.count) songs, \(named.count) with names, \(out.filter { $0.cueNames != nil }.count) edited: \(String(format: "%.1f", took)) ms")
    }

    @MainActor static func seen(_ lib: Library, _ view: some View, _ id: String) -> [String] {
        lib.choose("all")
        lib.entries.first { $0.track == id }.map(lib.select)
        let stand = Stand(view.foregroundStyle(.white).preferredColorScheme(.dark).buttonStyle(.plain), NSSize(width: 1100, height: 700))
        stand.pump(1)
        var out = [String]()
        func walk(_ e: Any, _ depth: Int) {
            guard depth < 80, let o = e as? NSObject else { return }
            for name in ["accessibilityLabel", "accessibilityTitle", "accessibilityValue", "accessibilityHelp", "toolTip", "stringValue"] where o.responds(to: NSSelectorFromString(name)) {
                if let text = o.value(forKey: name) as? String, !text.isEmpty { out.append(text) }
            }
            let kids = NSSelectorFromString("accessibilityChildren")
            if o.responds(to: kids), let list = o.perform(kids)?.takeUnretainedValue() as? [Any] { list.forEach { walk($0, depth + 1) } }
            if let view = o as? NSView { view.subviews.forEach { walk($0, depth + 1) } }
        }
        walk(stand.rig.root, 0)
        return out
    }
}
