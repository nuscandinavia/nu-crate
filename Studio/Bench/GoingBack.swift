import AppKit
import CryptoKit
import SwiftUI
import StudioKit

final class FrontWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

@main struct GoingBackCheck {
    final class Flag { var open = false, helper = false }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        CodexLink.shared.show(.ready, "ChatGPT account")
        let out = CommandLine.arguments.dropFirst().last { $0.hasPrefix("/") } ?? studioURL("build/shots/going-back").path
        if let room = ProcessInfo.processInfo.environment["BACKUPS_ROOM"] { try real(URL(fileURLWithPath: room)); return }
        try days()
        try page(out)
    }

    @MainActor static func days() throws {
        let f = try Fixture(1), calendar = Calendar.current, now = calendar.date(from: DateComponents(year: 2027, month: 1, day: 10, hour: 0, minute: 20))!
        func day(_ back: Double) -> String { LibraryBackupsPage.day(now.addingTimeInterval(-back * 3600), now) }
        f.check("days are named from the clock on the wall", day(0.2) == "Today" && day(1) == "Yesterday" && day(24) == "Yesterday" && !day(25).contains("day"), "\(day(0.2)) \(day(1)) \(day(25))")
        f.check("last year has its year", day(24 * 9).contains("2027") == false && day(24 * 12).contains("2026"), "\(day(24 * 9)) \(day(24 * 12))")
        try? FileManager.default.removeItem(at: f.folder)
        if f.failures > 0 { exit(1) }
    }

    @MainActor static func page(_ out: String) throws {
        let f = try Fixture(40), app = NSApplication.shared, files = FileManager.default
        f.lists = [f.shelf("10", "crate", ["1000", "1001", "1002", "1003"]), f.shelf("11", "small", ["1007", "1008", "1009"])]
        try f.write()
        let lib = try f.library(), tool = f.folder.appendingPathComponent("tool"), backups = f.folder.appendingPathComponent("backups"), flag = Flag()
        try files.createDirectory(at: backups, withIntermediateDirectories: true)
        func bridge(_ restore: String, publish: String = "exit 1") throws {
            try ("#!/bin/bash\necho \"$@\" >> \"\(f.folder.path)/asked\"\ncd \"\(backups.path)\"\ncase \"$1\" in\nbackups) cat ../list.json; exit;;\nrestore) \(restore); exit;;\nesac\n\(publish)\n")
                .write(to: tool, atomically: true, encoding: .utf8)
            chmod(tool.path, 0o755)
        }
        func asked() -> [String] { (f.file("asked").map { String(decoding: $0, as: UTF8.self) } ?? "").split(separator: "\n").map(String.init) }
        func event(_ words: [String: Any]) -> String { "echo '" + String(decoding: try! JSONSerialization.data(withJSONObject: words, options: .sortedKeys), as: UTF8.self) + "'" }
        let midnight = Calendar.current.startOfDay(for: Date()), noon = midnight.addingTimeInterval(43_620), today = [0.9, 0.6, 0.3].map { midnight.addingTimeInterval(Date().timeIntervalSince(midnight) * $0) }
        func item(_ name: String, _ date: Date, _ reason: String, _ state: String = "ready", _ tracks: Int? = 10_966, wrote: [Int]? = nil, current: Bool = false) -> [String: Any] {
            var row: [String: Any] = ["name": name, "at": date.timeIntervalSince1970, "tag": "", "reason": reason, "state": state, "size": 214_000_000, "current": current]
            if let tracks { (row["tracks"], row["lists"]) = (tracks, 212) }
            if let wrote { row["wrote"] = ["tracks": wrote[0], "lists": wrote[1], "tags": wrote[2], "sets": wrote[3]] }
            return row
        }
        func list(_ rows: [[String: Any]], cloud: Bool = false, broken: Bool = false) throws {
            try JSONSerialization.data(withJSONObject: ["event": "backups", "list": rows, "cloud": cloud, "broken": broken]).write(to: f.folder.appendingPathComponent("list.json"))
        }
        try bridge("exit 1")
        try list([])
        let publishing = Publishing(.init(python: tool, script: tool, library: f.folder, backups: backups), rekordbox: { flag.open }, agents: { flag.helper ? [.current] : [] }), model = LibraryBackups.shared
        Publishing.shared = publishing

        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), size = NSHostingView(rootView: sheet).fittingSize
        let host = NSHostingView(rootView: sheet.frame(width: size.width, height: size.height, alignment: .top).background(.black))
        host.safeAreaRegions = []
        let window = FrontWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        lib.panel = .settings
        _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        func pump(_ limit: Double, until done: () -> Bool = { false }) {
            let end = Date().addingTimeInterval(limit)
            while Date() < end && !done() {
                if let e = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.002), inMode: .default, dequeue: true) { app.sendEvent(e) }
                host.layoutSubtreeIfNeeded(); CATransaction.flush()
            }
        }
        func walk(_ o: NSObject, _ depth: Int = 0, _ take: (NSObject, [String]) -> Void) {
            guard depth < 80 else { return }
            func text(_ name: String) -> String? {
                let k = NSSelectorFromString(name)
                return o.responds(to: k) ? o.perform(k)?.takeUnretainedValue() as? String : nil
            }
            take(o, ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"].compactMap(text))
            let k = NSSelectorFromString("accessibilityChildren")
            guard o.responds(to: k), let list = o.perform(k)?.takeUnretainedValue() as? [Any] else { return }
            for c in list { if let c = c as? NSObject { walk(c, depth + 1, take) } }
        }
        func texts() -> [String] { var all = [String](); walk(host) { all += $1.filter { !$0.isEmpty } }; return all }
        func shows(_ text: String) -> Bool { texts().contains { $0.contains(text) || $0.contains(text.capitals) } }
        func count(_ start: String) -> Int { var hits = Set<ObjectIdentifier>(); walk(host) { o, said in if [start, start.capitals].contains(where: { said.first?.hasPrefix($0) == true }) { hits.insert(ObjectIdentifier(o)) } }; return hits.count }
        func press(_ label: String) {
            var hit: NSObject?
            walk(host) { if hit == nil, [label, label.capitals].contains($1.first) { hit = $0 } }
            guard let hit else { return f.check("find \(label)", false, "\(texts())") }
            typealias Press = @convention(c) (NSObject, Selector) -> Bool
            let k = NSSelectorFromString("accessibilityPerformPress")
            _ = unsafeBitCast(hit.method(for: k), to: Press.self)(hit, k)
            pump(0.4)
        }
        func data() { press("Library"); press("Library Files and backups") }
        func able(_ label: String) -> Bool? {
            var hit: NSObject?
            walk(host) { if hit == nil, [label, label.capitals].contains($1.first) { hit = $0 } }
            guard let hit else { return nil }
            typealias Able = @convention(c) (NSObject, Selector) -> Bool
            let k = NSSelectorFromString("isAccessibilityEnabled")
            return hit.responds(to: k) ? unsafeBitCast(hit.method(for: k), to: Able.self)(hit, k) : nil
        }
        func escape() {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                     windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
            app.postEvent(e, atStart: false)
            pump(0.3)
        }
        func shot(_ name: String) {
            pump(0.2)
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * 2, pixelsHigh: Int(size.height) * 2, bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = size
            host.cacheDisplay(in: host.bounds, to: rep)
            try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
            print("wrote", name)
        }
        func reread() { var done = false; Task { await model.read(lib); done = true }; pump(5) { done }; pump(0.2) }
        func restore(_ name: String, until: @escaping () -> Bool = { false }) {
            var done = false
            Task { await model.restore(lib, name); done = true }
            pump(8) { done || until() }
            pump(0.2)
        }

        pump(0.4)
        data(); pump(0.5) { shows("No backup yet") }
        f.check("Data has a part for it", shows("Rekordbox backups") && shows("Full Rekordbox library · before every write from NU CRATE · no audio files"))
        press("Show backups"); pump(0.4)
        f.check("nothing yet is said", shows("Created before every write to Rekordbox") && !shows("Show in Finder"), "\(texts())")
        shot("empty")
        escape()
        f.check("Escape goes back to Data", shows("Show backups") && lib.panel == .settings)

        let day = 86_400.0
        var rows = [item("a", today[0], "Before publishing", "ready", 10_971, wrote: [14, 1, 0, 0], current: true),
                    item("b", today[1], "Before publishing", wrote: [3, 0, 6, 0]),
                    item("c", today[2], "Before restoring a backup"),
                    item("d", noon.addingTimeInterval(-day), "Before publishing", wrote: [0, 0, 0, 2]),
                    item("e", noon.addingTimeInterval(-day - 7_200), "Before linking files", "ready", 10_940)]
        for n in 0..<14 { rows.append(item("n\(n)", noon.addingTimeInterval(-day * Double(3 + n / 2 * 4) - Double(n % 2) * 4_500), n % 3 == 0 ? "Before merging duplicates" : "Before publishing", "ready", 10_930 - 11 * n, wrote: n % 3 == 0 ? nil : [120 - n, n % 2, 0, 0])) }
        rows.append(item("one", noon.addingTimeInterval(-day * 420), "Before cleanup", "ready", 1))
        rows += [item("t1", noon.addingTimeInterval(-day * 50), "Before publishing", "thinned", nil), item("t2", noon.addingTimeInterval(-day * 51), "Before publishing", "incomplete", nil), item("o", noon.addingTimeInterval(-day * 52), "Before publishing", "older", nil), item("s", noon.addingTimeInterval(-day * 53), "Before publishing", "synced")]
        try list(rows)
        press("Decks"); data(); pump(1) { shows("Last backup ") && !shows("No backup yet") }
        let last = "Last backup " + SettingsBackup.when(today[0])
        f.check("Data says when the last one was made", shows(last), "\(texts())")
        shot("data")
        press("Show backups"); pump(0.4)
        f.check("days, reasons and tracks", ["Today", "Yesterday", "Before publishing", "Before restoring a backup", trackCount(10_971), "Show in Finder"].allSatisfy(shows), "\(texts())")
        f.check("what each publish wrote", shows("14 tracks and 1 playlist") && shows("2 sets"), "\(texts())")
        f.check("today's library is marked and has no button", shows("Current") && able("Restore the backup from " + SettingsBackup.when(today[0])) == nil)
        f.check("each other row has its button", count("Restore the backup from ") >= 4 && able("Restore the backup from " + SettingsBackup.when(today[1])) != false, "\(count("Restore the backup from "))")
        f.check("newest first, unusable ones left out", model.rows.count == 20 && model.days.first?.rows.map(\.name) == ["a", "b", "c"] && model.days.map(\.id) == model.days.map(\.id).sorted(by: >) && model.left == (2, 1, 1), "\(model.rows.count) \(model.left)")
        shot("page")
        func scroller(_ v: NSView) -> [NSScrollView] { (v as? NSScrollView).map { [$0] } ?? [] + v.subviews.flatMap(scroller) }
        if let scroll = scroller(host).last {
            for _ in 0..<6 { scroll.contentView.scroll(to: NSPoint(x: 0, y: max(0, (scroll.documentView?.frame.height ?? 0) - scroll.contentView.bounds.height))); scroll.reflectScrolledClipView(scroll.contentView); pump(0.15) }
        }
        f.check("the rest is counted at the end", shows("2 more backups incomplete, not restorable · 1 more backup from Cloud Library Sync, not restorable · 1 more backup unreadable in this version of NU CRATE"), "\(texts().suffix(6))")
        f.check("one track is one track", texts().contains { $0.lowercased().hasSuffix(", 1 track") } && !texts().contains { $0.lowercased().hasSuffix(", 1 tracks") })
        shot("end")
        escape()
        f.check("Escape is one level", shows("Show backups") && lib.panel == .settings)
        escape()
        f.check("a second Escape closes Settings", lib.panel == nil)
        lib.panel = .settings; pump(0.2)
        press("Show backups"); press("Library Browser"); data()
        f.check("another tab closes the page", shows("Show backups"))
        press("Show backups")

        let second = "Restore the backup from " + SettingsBackup.when(today[1])
        flag.open = true; publishing.look(); pump(0.2)
        f.check("Rekordbox open is said and nothing can be pressed", shows("Rekordbox is open") && shows("Quit it to restore a backup") && able(second) == false, "\(String(describing: able(second)))")
        shot("open")
        let before = asked().count
        restore("b")
        f.check("and nothing starts", asked().dropFirst(before).allSatisfy { !$0.hasPrefix("restore") } && publishing.phase == .idle && model.result == nil)
        flag.open = false; flag.helper = true; publishing.look(); pump(0.2)
        f.check("the helper is said, with a way to quit it", shows("Rekordbox background process active") && shows("Quit it") && able(second) == false)
        shot("helper")
        flag.helper = false; publishing.look(); pump(0.2)
        try list(rows, cloud: true); reread()
        f.check("a synced library is not touched", shows("Cloud Library Sync is on") && able(second) == false)
        shot("cloud")
        try list(rows, broken: true); reread()
        f.check("a damaged library can be replaced", shows("Rekordbox library unreadable") && able(second) != false)
        try list(rows); reread()

        let words = model.words(model.rows[1])
        f.check("the question says what goes back", ["Reverted: everything done in Rekordbox since then", "Back in Changes", "Backed up first", "Not affected: audio files"].allSatisfy(words.contains) && words.contains("Possibly missing there: changes published before"), words)
        let alert = NSAlert()
        alert.messageText = "Go back to \(SettingsBackup.when(model.rows[1].date))?"
        alert.informativeText = words
        alert.addButton(withTitle: "Restore"); alert.addButton(withTitle: "Cancel")
        alert.layout()
        if let box = alert.window.contentView, let rep = box.bitmapImageRepForCachingDisplay(in: box.bounds) {
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
            NSColor(white: 0.15, alpha: 1).setFill()
            box.bounds.fill()
            box.displayIgnoringOpacity(box.bounds, in: NSGraphicsContext.current!)
            NSGraphicsContext.current = nil
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out + "-question.png"))
        }

        try bridge(event(["event": "stage", "stage": "check"]) + "; " + event(["event": "refused", "reason": "This backup was changed. Rekordbox is unchanged."]) + "; exit 2")
        restore("b")
        f.check("a refusal is told in place", shows("This backup was changed. Rekordbox is unchanged.") && publishing.phase == .idle)
        shot("refused")
        try bridge(event(["event": "stage", "stage": "check"]) + "; kill -9 $$")
        restore("b")
        f.check("a stop before the write leaves all as it was", shows("The backup could not be checked. Nothing was restored."), "\(String(describing: model.result))")

        let halted = #"{"library":"x","backup":"/x/b","notes":[{"to":"b","kept":"k","since":1,"at":2,"lost":0,"last":""}]}"#
        try bridge(event(["event": "stage", "stage": "write"]) + "; echo '\(halted)' > .publish-pending.json; kill -9 $$")
        restore("b")
        f.check("a restore that was cut off can be finished", shows("Last restore interrupted") && shows("Finish the restore") && able(second) == false && publishing.halted == "b", "\(texts().prefix(20))")
        shot("cut")
        try bridge(event(["event": "back", "backup": "b", "kept": "k", "tracks": 1, "lists": 1, "lost": 0]) + "; rm .publish-pending.json")
        press("Finish the restore"); pump(3) { !publishing.cut }
        f.check("and is", !publishing.cut && publishing.halted == nil && asked().contains { $0.hasPrefix("restore --backup b ") }, "\(asked().suffix(2))")

        try bridge(["check", "backup", "write"].map { event(["event": "stage", "stage": $0]) + "; sleep 0.5" }.joined(separator: "; ") + "; " + event(["event": "back", "backup": "b", "kept": "k", "tracks": 1, "lists": 1, "lost": 3]))
        restore("b") { if case .running(_, 0.6) = publishing.phase { true } else { false } }
        f.check("each step is named", shows("Restoring the library") && shows("Keep Rekordbox closed") && shows("Progress") && able(second) == false, "\(publishing.phase)")
        shot("running")
        pump(5) { model.result != nil }; pump(0.3)
        f.check("the result is told", shows("Rekordbox restored · \(SettingsBackup.when(model.rows[1].date))") && shows("Previous state saved in this list"), "\(texts().prefix(20))")
        shot("back")

        try turns(f, lib, publishing, model, bridge: bridge, list: list, item: item, event: event, pump: pump, shows: shows, shot: shot)
        f.finish()
    }

    @MainActor static func turns(_ f: Fixture, _ lib: Library, _ publishing: Publishing, _ model: LibraryBackups, bridge: (String, String) throws -> Void,
                                 list: ([[String: Any]], Bool, Bool) throws -> Void, item: (String, Date, String, String, Int?, [Int]?, Bool) -> [String: Any],
                                 event: ([String: Any]) -> String, pump: (Double, () -> Bool) -> Void, shows: (String) -> Bool, shot: (String) -> Void) throws {
        let first = f.lists
        func adopt(_ next: [[String: Any]]) throws {
            f.lists = next
            var update = try LibraryUpdate(LibrarySource.read(f.bytes())!, lib.added, lib.removals, lib.history, fresh: true)
            update.compare(lib.tracks)
            precondition(lib.adopt(update))
            pump(0.3) { false }
        }
        func trimmed(_ from: [[String: Any]], _ id: String, _ ids: [String]) -> [[String: Any]] { from.map { row in row["id"] as? String == id ? row.merging(["ids": ids]) { $1 } : row } }
        func remove(_ id: String, _ n: Int) { lib.choose(id); pump(0.2) { false }; lib.select(lib.entries[n]); lib.removeEntries(); pump(0.1) { false } }
        func publish(_ name: String) throws -> Date {
            let was = Date()
            pump(0.1) { false }
            try bridge("exit 1", "echo '{\"backup\":\"\(name)\",\"date\":\(Date().timeIntervalSince1970),\"tracks\":0,\"lists\":1}' > .publish-last.json\necho '{\"event\":\"done\",\"tracks\":0,\"lists\":1,\"files\":0}'")
            publishing.publish(lib, [Removals.listsRow])
            pump(5) { !publishing.phase.busy }
            pump(0.2) { false }
            return was
        }
        func back(_ name: String, _ since: Date) throws {
            let note = "{\"notes\":[{\"to\":\"\(name)\",\"kept\":\"k\",\"since\":\(since.timeIntervalSince1970),\"at\":\(Date().timeIntervalSince1970 + 0.05),\"lost\":0,\"last\":\"\"}]}"
            try bridge("rm -f .publish-last.json; echo '\(note)' > .library-restored.json; " + event(["event": "back", "backup": name, "kept": "k", "tracks": 40, "lists": 2, "lost": 0]), "exit 1")
            var done = false
            Task { await model.restore(lib, name); done = true }
            pump(8) { done }
            pump(0.2) { false }
        }
        func waits() -> [String] { lib.cut.spots.keys.sorted() }

        remove("10", 1)
        let one = try publish("2026-01-01-000001-publish")
        let second = trimmed(first, "10", ["1000", "1002", "1003"])
        try adopt(second)
        f.check("the first publish is in Rekordbox", waits().isEmpty, "\(lib.cut)")
        remove("11", 0)
        let two = try publish("2026-01-01-000002-publish")
        let third = trimmed(second, "11", ["1008", "1009"])
        try adopt(third)
        f.check("so is the second", waits().isEmpty && f.file("published/log.json") != nil, "\(lib.cut)")

        try back("2026-01-01-000001-publish", one)
        try adopt(first)
        f.check("back before both, both wait again", waits() == ["10", "11"] && lib.lists.first { $0.id == "10" }?.ids == ["1000", "1002", "1003"] && lib.lists.first { $0.id == "11" }?.ids == ["1008", "1009"], "\(lib.cut)")
        f.check("the note is used once", f.file("backups/.library-restored.json") == nil)
        publishing.compare(lib); pump(0.4) { false }
        f.check("nothing is published by itself", publishing.phase == .idle && publishing.last == nil)
        try back("2026-01-01-000002-publish", two)
        try adopt(second)
        f.check("forward to between them, only the second waits", waits() == ["11"], "\(lib.cut)")
        try back("2026-01-01-000001-publish", one)
        try adopt(first)
        f.check("and back once more", waits() == ["10", "11"], "\(lib.cut)")
        let last = try publish("2026-01-01-000003-publish")
        try adopt(third)
        f.check("both go together the next time", waits().isEmpty, "\(lib.cut)")
        try back("2026-01-01-000003-publish", last)
        try adopt(first)
        f.check("and come back together", waits() == ["10", "11"], "\(lib.cut)")
        let again = try f.library()
        f.check("the same after a new start", again.cut.spots.keys.sorted() == ["10", "11"], "\(again.cut)")
        try list([item("2026-01-01-000003-publish", last, "Before publishing", "ready", 40, [0, 1, 0, 0], true)], false, false)
    }

    @MainActor static func real(_ room: URL) throws {
        let f = try Fixture(1), files = FileManager.default, data = room.appendingPathComponent("app"), source = room.appendingPathComponent("lib"), backups = room.appendingPathComponent("backups")
        precondition(!source.resolvingSymlinksInPath().path.contains("/Library/Pioneer") && !backups.resolvingSymlinksInPath().path.contains("onelibrary"))
        setenv("NU_REKORDBOX", "nobody-is-called-this", 1)
        for folder in [data, backups] {
            try? files.removeItem(at: folder)
            try files.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        let tool = studioURL("Rekordbox/target/release/studio_library"), task = Process()
        (task.executableURL, task.arguments, task.standardOutput) = (tool, ["snapshot", "--library", source.path, "--out", data.appendingPathComponent("catalog.json").path], FileHandle.nullDevice)
        try task.run(); task.waitUntilExit()
        f.check("the library is read", task.terminationStatus == 0)
        let lib = try Library(data: data, saves: true), refresh = LibraryRefresh(lib, library: source, program: tool, words: ["snapshot"]), model = LibraryBackups.shared
        let publishing = Publishing(.init(program: tool, start: ["tracks"], library: source, backups: backups), rekordbox: { false }, agents: { [] })
        Publishing.shared = publishing
        _ = Turns.look(lib, nil)
        func settle() { f.wait(180) { !publishing.phase.busy }; f.wait(180) { !publishing.settling }; f.wait(0.6) { false } }
        func reread() { var done = false; Task { await model.read(lib); done = true }; f.wait(60) { done } }
        func restore(_ name: String) { var done = false; Task { await model.restore(lib, name); done = true }; f.wait(180) { done }; settle(); reread() }
        func digest() -> [String] { LibraryRefresh.names.map { (try? Data(contentsOf: source.appendingPathComponent($0))).map { $0.isEmpty ? "" : SHA256.hash(data: $0).description } ?? "" } }
        reread()
        f.check("no backup yet", model.rows.isEmpty && model.all?.isEmpty == true && !model.cloud && !model.broken)
        let run = String(Int(Date().timeIntervalSince1970)), start = digest(), others = Set(lib.history.map(\.original.id)), open = lib.catalog.tracks.filter { !others.contains($0.id) && !$0.protected && $0.rawCues == nil && !$0.path.isEmpty }, songs = open.prefix(6).map(\.id), known = lib.lists.first { $0.kind == 4 }!
        func mine() -> Int { publishing.plan?.tracks.count { !others.contains($0.id) } ?? -1 }
        func settled() -> Bool { mine() == 0 && publishing.plan?.lists.isEmpty == true }
        for id in songs.prefix(3) { lib.patchInfo(id: id) { $0.comment = "One " + run } }
        lib.smartChange(["do": "rename", "id": known.id, "name": "Bench " + run])
        let entries = lib.catalog.lists.first { $0.kind == 0 && Set($0.ids).count == $0.ids.count && $0.ids.count > 5 }!
        lib.choose(entries.id); lib.select(lib.entries[2]); lib.removeEntries()
        publishing.enter(lib); f.wait(20) { mine() == 3 }
        publishing.publish(lib, songs.prefix(3) + [known.id, Removals.listsRow]); settle()
        f.check("the first publish", publishing.phase == .done(3, 2) && lib.cut.isEmpty && publishing.smart.isEmpty, "\(publishing.phase) \(lib.cut.spots.count) \(publishing.smart.count)")
        let middle = digest()
        for id in songs.suffix(3) { lib.patchInfo(id: id) { $0.comment = "Two " + run } }
        lib.persist([Shelf(id: UUID().uuidString.lowercased(), name: "Bench List " + run, parent: "root", order: 0, kind: 0, ids: Array(songs), unavailable: false)])
        publishing.compare(lib); f.wait(20) { mine() == 3 && publishing.plan?.lists.count == 1 }
        publishing.publish(lib, songs.suffix(3) + (publishing.plan?.lists.map(\.id) ?? [])); settle()
        f.check("the second publish", publishing.phase == .done(3, 1) && settled(), "\(publishing.phase)")
        let end = digest()
        let clock = Date()
        reread()
        print(String(format: "list %.2f s", Date().timeIntervalSince(clock)))
        f.check("both are listed", model.rows.count == 2 && model.rows.allSatisfy { !$0.current && $0.reason == "Before publishing" && $0.tracks == lib.catalog.tracks.count } && model.rows.map { $0.wrote?.tracks } == [3, 3],
                "\(model.rows.map { ($0.tracks ?? 0, $0.current) }) \(lib.catalog.tracks.count)")
        f.check("everything of them is recorded", model.rows.last.map { !model.words($0).contains("may be missing") } == true)
        let rows = model.rows.map(\.name), from = Date()
        restore(rows[1])
        print(String(format: "restore and reading %.1f s, runs %d", Date().timeIntervalSince(from), refresh.runs))
        f.wait(20) { mine() == 6 }
        f.check("before both", digest() == start && model.result.map { if case .back(_, 0) = $0 { true } else { false } } == true, "\(String(describing: model.result))")
        f.check("all of it waits again", mine() == 6 && publishing.plan?.lists.count == 1 && publishing.smart.map(\.id) == [known.id] && lib.cut.spots.keys.sorted() == [entries.id] && publishing.last == nil,
                "\(mine()) \(publishing.smart.count) \(lib.cut.spots.count)")
        f.check("the state before is in the list", model.rows.count == 3 && model.rows[0].reason == "Before restoring a backup" && model.rows.filter(\.current).map(\.name) == [rows[1]], "\(model.rows.map(\.reason))")
        let kept = model.rows[0].name
        restore(rows[0]); f.wait(20) { mine() == 3 }
        f.check("forward to between them", digest() == middle && mine() == 3 && publishing.plan?.lists.count == 1 && publishing.smart.isEmpty && lib.cut.isEmpty, "\(mine()) \(publishing.smart.count) \(lib.cut.spots.count)")
        restore(kept); f.wait(20) { mine() == 0 }
        f.check("and to the end", digest() == end && settled() && publishing.smart.isEmpty && lib.cut.isEmpty, "\(mine())")
        restore(kept)
        f.check("the same state is refused in plain words", model.result == .failed("Your library is already in this state."), "\(String(describing: model.result))")
        f.finish()
    }
}
