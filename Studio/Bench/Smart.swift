import AppKit
import StudioKit
import SwiftUI

final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

@main struct SmartBench {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let plain = CommandLine.arguments.drop { $0 != "--preview" }.dropFirst().map { $0 }
        let out = plain[0]
        try made(out)
        if plain.count > 1 { try real(plain[1]) }
        print(failures == 0 ? "ALL PASS" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }
    @MainActor static var failures = 0
    @MainActor static func check(_ name: String, _ ok: Bool, _ detail: @autoclosure () -> String = "") {
        if !ok { failures += 1 }
        print(ok ? "PASS" : "FAIL", name, ok ? "" : detail())
    }

    @MainActor static func made(_ out: String) throws {
        let f = try Fixture(400)
        let genres = ["DNB", "UKG", "House", "Techno", ""], names = ["Night Drive", "Low Tide", "Paper Moon", "Glass", "Northern Line"]
        for i in f.tracks.indices {
            f.tracks[i].merge(["genre": genres[i % 5], "title": "\(names[i % 5]) \(i)", "rating": i % 6, "released": String(format: "2026-%02d-%02d", i % 12 + 1, i % 28 + 1)]) { $1 }
        }
        func rule(_ id: Int, _ all: Bool, _ lines: [(String, Int, String, String)]) -> String {
            "<NODE Id=\"\(id)\" LogicalOperator=\"\(all ? 1 : 2)\" AutomaticUpdate=\"0\">" + lines.map {
                "<CONDITION PropertyName=\"\($0.0)\" Operator=\"\($0.1)\" ValueUnit=\"\($0.3)\" ValueLeft=\"\($0.2)\" ValueRight=\"\"/>"
            }.joined() + "</NODE>"
        }
        let dnb = rule(22, true, [("genre", 1, "DNB", ""), ("rating", 3, "3", "")]), fresh = rule(23, true, [("dateReleased", 6, "6", "month"), ("myTag", 8, "501", "")])
        let shaped = rule(26, false, [("genre", 8, "UKG", ""), ("bpm", 5, "12000", "0"), ("grouping", 1, "7", ""), ("rating", 3, "3", ""), ("myTag", 8, "501", ""), ("dateReleased", 3, "2026-06-30", "")])
            .replacingOccurrences(of: "ValueLeft=\"12000\" ValueRight=\"\"", with: "ValueLeft=\"12000\" ValueRight=\"12650\"")
        var lists: [[Any]] = [["20", "Club", "root", 1, 1, ""], ["21", "Friday", "root", 2, 0, ""], ["22", "DNB favorites", "20", 1, 4, dnb], ["23", "New and rolling", "root", 3, 4, fresh],
                              ["24", "Warm up", "20", 2, 0, ""], ["25", "Archive", "root", 4, 1, ""], ["26", "Peak time", "root", 5, 4, shaped]]
        func write() throws {
            let rows: [Any] = f.tracks.enumerated().map { i, t in
                [t["id"]!, [t["title"]!, t["artist"]!, "", "", "", "", t["genre"]!, "", t["key"]!, "", "", "", ""], [12000, 120, t["rating"]!, 0, 0, 2026], ["", "", t["released"]!], i % 3 == 0 ? [501] : [Int]()] as [Any]
            }
            let file: [String: Any] = ["version": 1, "tracks": rows, "tags": [["501", "ROLL", "Mood", false], ["502", "DEEP", "Mood", false], ["503", "VOX", "Parts", false]],
                                       "colors": [[1, "Pink"], [7, "Blue"]], "keys": ["8A", "9A", "Am"], "lists": lists, "taken": [String]()]
            try JSONSerialization.data(withJSONObject: file).write(to: f.folder.appendingPathComponent("smart.json"))
            f.lists = lists.map { ["id": $0[0], "name": $0[1], "parent": $0[2], "order": $0[3], "kind": $0[4], "ids": $0[4] as! Int == 0 ? ["1001", "1002"] : [String](), "unavailable": $0[4] as! Int == 4] }
            try f.write()
        }
        try write()
        let lib = try f.library()
        func shelf(_ id: String) -> Shelf? { lib.lists.first { $0.id == id } }
        func named(_ name: String) -> Shelf? { lib.lists.first { $0.name == name } }
        let start = shelf("22")!.ids
        check("a list has its tracks", start.count == 27 && start.allSatisfy { lib.tracks[$0]!.genre == "DNB" && lib.tracks[$0]!.rating > 3 } && !shelf("22")!.unavailable, "\(start.count)")
        check("other lists are as they were", shelf("21")!.ids == ["1001", "1002"] && lib.lists.map(\.id) == ["20", "21", "23", "25", "26", "22", "24"], "\(lib.lists.map(\.id))")

        lib.opened = ["20"]
        lib.choose("22")
        let size = NSSize(width: 1480, height: 946), host = NSHostingView(rootView: StudioHome(lib: lib))
        host.safeAreaRegions = []
        let window = KeyWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        func pump(_ t: Double = 0.2) {
            let end = Date().addingTimeInterval(t)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004)); host.layoutSubtreeIfNeeded(); CATransaction.flush() }
        }
        func shot(_ view: NSView, _ name: String) {
            let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        }
        func sheet(_ panel: Panel, _ name: String, _ body: (Stand) -> Void = { _ in }) {
            let probe = NSHostingView(rootView: StudioSheet(lib: lib, panel: panel).environmentObject(StudioTiming()))
            let stand = Stand(StudioSheet(lib: lib, panel: panel).environmentObject(StudioTiming()), probe.fittingSize)
            stand.pump(0.4)
            check("\(name): no text box is active", !(stand.rig.window.firstResponder is NSTextView))
            stand.shot(out, name)
            body(stand)
            if stand.failed > 0 { failures += stand.failed }
        }
        pump(1)
        lib.select(lib.entries[3])
        let gone = lib.entries[3].track, next = lib.entries[4].track
        lib.patchInfo(id: gone) { $0.rating = 2 }
        check("a new rating takes the track out at once", shelf("22")!.ids == start.filter { $0 != gone } && !lib.rows.contains(gone))
        check("the next row is chosen", lib.selected == next, "\(lib.selected ?? "none")")
        lib.patchInfo(id: "1001") { $0.genre = "dnb"; $0.rating = 5 }
        check("a new genre brings one in", shelf("22")!.ids.contains("1001") && lib.rows.contains("1001"))
        lib.undoBrowserEdit(); lib.undoBrowserEdit()
        check("undo puts both back", shelf("22")!.ids == start && lib.rows == start)
        check("a track cannot be dropped on it", !lib.drop([DeckDropTarget.prefix + "1001"], on: "22") || shelf("22")!.ids == start)
        lib.message = ""

        var draft = SmartDraft(name: "House over three", all: true, rows: [SmartRow(property: "genre", operator: 1, left: "house"), SmartRow(property: "rating", operator: 3, left: "3")])
        try lib.smartSave(draft, id: nil, parent: "20")
        let new = named("House over three")!
        check("a new list opens and is filled", lib.folder == new.id && new.parent == "20" && new.ids == lib.allIDs.filter { lib.tracks[$0]!.genre == "House" && lib.tracks[$0]!.rating > 3 } && lib.rows == new.ids && lib.smart.states[new.id] == "new", "\(new.ids.count)")
        draft.name = "House"; draft.rows[1].left = "4"
        try lib.smartSave(draft, id: new.id, parent: nil)
        check("saving changes it in place", shelf(new.id)?.name == "House" && lib.rows == shelf(new.id)!.ids && lib.rows.allSatisfy { lib.tracks[$0]!.rating == 5 })
        PlaylistDraft.renamed = shelf("22")
        lib.panel = .create; pump(0.6); lib.panel = nil; pump(0.6)
        check("rename", lib.smartChange(["do": "rename", "id": "22", "name": "DNB best"]) && shelf("22")!.name == "DNB best" && lib.smart.states["22"] == "changed")
        lib.smartCopy(shelf("23")!)
        check("duplicate sits below", lib.lists.filter { $0.parent == "root" }.map(\.name) == ["Club", "Friday", "New and rolling", "New and rolling copy", "Archive", "Peak time"] && named("New and rolling copy")!.ids == shelf("23")!.ids)
        check("move", lib.smartChange(["do": "move", "id": "23", "parent": "20"]) && shelf("23")!.parent == "20" && lib.smartChange(["do": "shift", "id": "23", "by": -1]))
        check("in the right place", lib.lists.filter { $0.parent == "20" }.map(\.name) == ["DNB best", "Warm up", "New and rolling", "House"], "\(lib.lists.filter { $0.parent == "20" }.map(\.name))")
        lib.choose("26")
        lib.smartDelete(shelf("26")!)
        check("deleting the open list shows all tracks", shelf("26") == nil && lib.folder == "all")
        lib.undoBrowserEdit()
        check("undo brings it back", shelf("26") != nil && lib.smart.states["26"] == nil)
        lib.undoBrowserEdit(); lib.undoBrowserEdit()
        check("undo of a move", shelf("23")!.parent == "root" && lib.smart.states["23"] == nil, "\(shelf("23")!.parent)")
        check("a restart keeps it all", try f.library().shelved == lib.shelved)
        lib.message = ""
        lib.choose("22"); pump(0.6)
        shot(host, "sidebar")

        SmartSheet.id = "26"
        sheet(.smart, "editor") { stand in
func says(_ v: Any, _ depth: Int = 0) -> [String] {
                guard depth < 60, let o = v as? NSObject else { return [] }
                func text(_ name: String) -> String? { let s = NSSelectorFromString(name); return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() as? String : nil }
                let kids = NSSelectorFromString("accessibilityChildren")
                let inside = o.responds(to: kids) ? o.perform(kids)?.takeUnretainedValue() as? [Any] ?? [] : []
                return [text("accessibilityLabel"), text("accessibilityValue")].compactMap { $0 } + inside.flatMap { says($0, depth + 1) }
            }
            let heard = says(stand.rig.root)
            check("and every rule in words", ["Genre", "UKG", "BPM", "120", "126.5", "Blue", "ROLL", "2026-06-30"].allSatisfy(heard.contains), "\(heard)")
            check("editor shows the live count", heard.contains(trackCount(shelf("26")!.ids.count)), "\(heard.filter { $0.contains("track") })")
        }
        (SmartSheet.id, SmartSheet.left) = (nil, [:])
        sheet(.smart, "new")
        (SmartSheet.id, SmartSheet.left) = (nil, [:])
        PlaylistDraft.renamed = nil
        sheet(.create, "name") { stand in
            stand.press("Intelligent playlist…")
            check("the name sheet leads to the editor", lib.panel == .smart && SmartSheet.id == nil && SmartSheet.start != nil)
            lib.panel = nil
            SmartSheet.start = nil
        }
        lib.smartDelete(shelf("23")!)
        lib.smartChange(["do": "move", "id": named("New and rolling copy")!.id, "parent": "20"])
        var changed: SmartDraft = try lib.smart.ask(["do": "open", "id": "22"])
        changed.rows.append(SmartRow(property: "dateReleased", operator: 6, left: "3", unit: "month"))
        try lib.smartSave(changed, id: "22", parent: nil)
        func publish(_ name: String) {
            let publishing = Publishing(nil) { false }
            publishing.enter(lib)
            let stand = Stand(PublishPanel(lib: lib, publishing: publishing, doubts: []) {}.frame(width: 600, height: 659, alignment: .top).background(.black).buttonStyle(.plain), NSSize(width: 600, height: 659))
            stand.pump(0.6)
            check("\(name): every change is listed", publishing.smart == lib.smart.changes() && publishing.smart.count == lib.smart.waiting, "\(publishing.smart.count) \(lib.smart.waiting)")
            check("\(name): what clashes is not chosen", publishing.smart.allSatisfy { publishing.chosen($0) == ($0.state != "both") })
            stand.shot(out, name)
            if stand.failed > 0 { failures += stand.failed }
        }
        publish("publish")

        lists[2][1] = "DNB from Rekordbox"
        lists[2][5] = rule(22, true, [("genre", 1, "DNB", ""), ("rating", 1, "5", "")])
        f.change("1002", ["rating": 5])
        try write()
        var update = try LibraryUpdate(Library.readCatalog(f.folder.appendingPathComponent("catalog.json")), lib.history)
        update.compare(lib.tracks)
        check("a refresh is taken", lib.adopt(update) && lib.smart.states["22"] == "both" && shelf("22")!.name == "DNB best" && lib.smart.clash == 1)
        lib.message = ""
        publish("choose")
        check("nothing is written before a choice", (try? lib.smart.plan(["22"])) == nil)
        lib.smartChange(["do": "keep", "id": "22", "mine": false])
        check("the Rekordbox version can stay", shelf("22")!.name == "DNB from Rekordbox" && lib.smart.states["22"] == nil)
        lib.undoBrowserEdit()
        check("and undo asks again", lib.smart.states["22"] == "both")
        window.contentView = nil
        try? FileManager.default.removeItem(at: f.folder)
    }

    @MainActor static func real(_ from: String) throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("nu-smart-\(ProcessInfo.processInfo.processIdentifier)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        for name in ["catalog.json", "catalog.source.json", "sets.json", "smart.json"] {
            try FileManager.default.copyItem(atPath: "\(from)/\(name)", toPath: folder.appendingPathComponent(name).path)
        }
        let clock = ContinuousClock()
        func ms(_ d: Duration) -> String { String(format: "%.1f ms", Double(d.components.attoseconds) / 1e15 + Double(d.components.seconds) * 1000) }
        func middle(_ times: [Duration]) -> String { "\(ms(times.sorted()[times.count / 2])), worst \(ms(times.max()!))" }
        print("     open and evaluate every list:", middle((0..<9).map { _ in clock.measure { _ = SmartStore(folder, saves: false) } }))
        let lib = try Library(data: folder, saves: true)
        let smart = lib.lists.filter { $0.kind == 4 }
        check("every list of the library is evaluated", smart.count > 50 && smart.allSatisfy { !$0.unavailable }, "\(smart.count)")
        print("     \(smart.count) lists, \(smart.reduce(0) { $0 + $1.ids.count }) members, \(lib.tracks.count) tracks")
        let ids = Array(lib.allIDs.prefix(60))
        var stars = [Duration]()
        for id in ids { stars.append(clock.measure { lib.patchInfo(id: id) { $0.rating = $0.rating == 4 ? 3 : 4 } }) }
        print("     one rating, everything included:", middle(stars))
        let many = Array(lib.allIDs.prefix(2000))
        print("     2000 ratings in one step, lists only:", ms(clock.measure { _ = lib.smart.follow(many, lib.tracks, lib.original); lib.showSmart() }))
        while lib.undoBrowserEdit() {}
        print("     live count in the editor:", middle((0..<30).map { n in clock.measure {
            struct Found: Decodable { let tracks: Int }
            let _: Found? = try? lib.smart.ask(["do": "count", "draft": SmartStore.plain(SmartDraft(name: "x", all: true, rows: [SmartRow(property: "genre", operator: 8, left: "d"), SmartRow(property: "name", operator: 8, left: "\(n)")]))])
        } }))
    }
}
