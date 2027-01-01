import AppKit
import SwiftUI
import StudioKit

private struct Picture: View {
    let titles: [String]
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(titles, id: \.self) { Text($0).foregroundStyle(.white.opacity(0.92)).padding(.horizontal, 14).padding(.vertical, 3) }
        }.font(.system(size: 13)).padding(6).frame(minWidth: 180, alignment: .leading).fixedSize().background(RoundedRectangle(cornerRadius: 9).fill(Color(white: 0.17))).padding(12).background(.black)
    }
}

@main struct Backups {
    static let files = FileManager.default
    static let noon = Calendar.current.date(from: DateComponents(year: 2026, month: 10, day: 5, hour: 12))!

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        if words.first == "make" { make(URL(fileURLWithPath: words[1])) }
        if words.first == "restore" { restore(URL(fileURLWithPath: words[1]), words[2], words[3]) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        var failures = 0
        for part in [daily, failing, back, killed, cost] {
            let f = try Fixture(40)
            try autoreleasepool { try part(f) }
            failures += f.failures
            try files.removeItem(at: f.folder)
        }
        let f = try Fixture(40)
        try pictures(f, words[0])
        if failures > 0 { f.check("the parts above", false, "\(failures) failed") }
        f.finish()
    }

    @MainActor static func names(_ f: Fixture) -> [String] { SettingsBackup(folder: f.folder).all.map(\.url.lastPathComponent) }
    static func tree(_ folder: URL) -> [String] {
        (files.enumerator(atPath: folder.path)?.allObjects as? [String] ?? []).filter { path in
            var inside: ObjCBool = false
            return files.fileExists(atPath: folder.appendingPathComponent(path).path, isDirectory: &inside) && !inside.boolValue
        }.sorted()
    }
    @MainActor static func put(_ f: Fixture, _ path: String, _ text: String) throws {
        let place = f.folder.appendingPathComponent(path)
        try files.createDirectory(at: place.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: place)
    }
    @MainActor static func check(_ daily: DailyBackup, _ f: Fixture, _ at: Date) {
        let runs = daily.runs
        daily.check(at)
        f.wait(10) { daily.runs > runs }
    }

    @MainActor static func daily(_ f: Fixture) throws {
        UserDefaults.standard.set("kept", forKey: "studio.bench.choice")
        UserDefaults.standard.set("all", forKey: "studio.folder")
        UserDefaults.standard.set("other", forKey: "elsewhere")
        let lib = try f.library(), daily = DailyBackup()
        lib.patchInfo(id: "1001") { $0.rating = 3 }
        for path in ["covers/1001.jpg", "added/ab.json", "controllers/Deck One.json", "filetags/pending.json", "analysis/results.json", "analysis/lessons.json", "usb/one/choice.json", "smart-lists.json", "taglist.json"] { try put(f, path, "[\"\(path)\"]") }
        let made = ["resume.json", "sets.json", "order.bin", "catalog.source.json", "filetags/undo/1.json", "analysis/cache/1.bin", "usb/one/state.json", "stems/1.bin", "kin.json"]
        for path in made { try put(f, path, "[]") }
        lib.units[0].load(id: "1000", title: "", artist: "", key: "", genre: "", path: f.tracks[0]["path"] as! String, duration: 120, bpm: 120, first: 0, hot: [:], memory: [], protected: true)
        lib.units[0].playPause()
        daily.start(lib, after: 0.05, every: 0.1)
        f.wait(0.6) { false }
        f.check("not while a deck plays", daily.runs == 0 && names(f).isEmpty && !DailyBackup.calm(lib))
        lib.units[0].pause()
        lib.exportBusy = true
        f.wait(0.3) { false }
        f.check("not while a USB is written", daily.runs == 0)
        lib.exportBusy = false
        f.wait(5) { daily.runs > 0 }
        f.check("once it is calm", names(f).count == 1 && daily.issue.isEmpty && daily.last != nil, "\(names(f)) \(daily.issue)")
        let first = f.folder.appendingPathComponent("Backups/" + names(f)[0]), inside = tree(first)
        print("     in it:", inside.joined(separator: ", "))
        f.check("everything that cannot be made again", ["changes.json", "covers/1001.jpg", "added/ab.json", "controllers/Deck One.json", "filetags/pending.json", "analysis/results.json", "analysis/lessons.json", "usb/one/choice.json", "smart-lists.json", "taglist.json", "settings.plist", "backup.json"].allSatisfy(inside.contains))
        f.check("nothing that can", !inside.contains("catalog.json") && made.allSatisfy { !inside.contains($0) })
        let settings = try PropertyListSerialization.propertyList(from: Data(contentsOf: first.appendingPathComponent("settings.plist")), format: nil) as? [String: Any]
        f.check("the app's own settings", settings?["studio.bench.choice"] as? String == "kept" && settings?["studio.folder"] == nil && settings?["elsewhere"] == nil, "\(settings ?? [:])")
        f.check("only for you", (try files.attributesOfItem(atPath: first.path)[.posixPermissions] as? Int) == 0o700)
        f.wait(0.5) { false }
        f.check("once a day", daily.runs == 1 && names(f).count == 1, "\(daily.runs)")

        let days = DailyBackup()
        days.start(lib, after: 1000, every: 1000)
        check(days, f, Date().addingTimeInterval(86_400))
        f.check("no new one when nothing changed", days.runs == 1 && names(f).count == 1)
        try files.removeItem(at: f.folder.appendingPathComponent("Backups"))
        var own = [String]()
        for n in 0..<60 {
            let day = Calendar.current.date(byAdding: .day, value: n, to: noon)!
            lib.patchInfo(id: "1002") { $0.rating = n % 5 + 1 }
            check(days, f, day)
            if n % 20 == 3 { own.append(try SettingsBackup(folder: f.folder).make(at: day.addingTimeInterval(3600)).lastPathComponent) }
        }
        let left = names(f).filter { !own.contains($0) }.map { String($0.prefix(10)) }
        print("     after sixty days:", left.joined(separator: " "))
        f.check("seven days and four weeks stay", left.count == 11 && Array(left.prefix(7)) == ["2026-12-03", "2026-12-02", "2026-12-01", "2026-11-30", "2026-11-29", "2026-11-28", "2026-11-27"] , "\(left)")
        f.check("yours are never removed", own.count == 3 && own.allSatisfy(names(f).contains))
        f.check("no drafts", try files.contentsOfDirectory(atPath: f.folder.appendingPathComponent("Backups").path).allSatisfy { !$0.hasPrefix(".") })
    }

    @MainActor static func failing(_ f: Fixture) throws {
        let lib = try f.library(), daily = DailyBackup(), locked = f.folder.appendingPathComponent("smart-lists.json")
        lib.patchInfo(id: "1001") { $0.rating = 3 }
        try put(f, "smart-lists.json", "[]")
        try files.setAttributes([.posixPermissions: 0], ofItemAtPath: locked.path)
        daily.start(lib, after: 1000, every: 1000)
        check(daily, f, noon)
        f.check("a failed one says so", daily.issue == "Daily backup failed · The data folder is locked. · Automatic retry" && lib.message.isEmpty && names(f).isEmpty, daily.issue + lib.message)
        f.check("and leaves nothing half", (try? files.contentsOfDirectory(atPath: f.folder.appendingPathComponent("Backups").path))?.isEmpty == true)
        let runs = daily.runs
        daily.check(noon.addingTimeInterval(120))
        f.wait(0.3) { false }
        f.check("it waits a little", daily.runs == runs)
        try files.setAttributes([.posixPermissions: 0o600], ofItemAtPath: locked.path)
        check(daily, f, noon.addingTimeInterval(700))
        f.check("then it is made and the words go", daily.issue.isEmpty && names(f).count == 1, daily.issue)
    }

    @MainActor static func back(_ f: Fixture) throws {
        let lib = try f.library(), daily = DailyBackup(), place = SettingsBackup(folder: f.folder)
        f.check("nothing to finish", DailyBackup.finish(f.folder) == nil)
        lib.patchInfo(id: "1001") { $0.rating = 3 }
        lib.persist([Shelf(id: "nu-1", name: "Mine", parent: "root", order: 0, kind: 0, ids: ["1001"], unavailable: false)])
        try put(f, "covers/1001.jpg", "one")
        UserDefaults.standard.set("then", forKey: "studio.bench.choice")
        let old = try place.make(at: noon).lastPathComponent
        lib.patchInfo(id: "1001") { $0.rating = 5 }
        lib.patchInfo(id: "1002") { $0.rating = 1 }
        lib.persist([])
        try put(f, "covers/1001.jpg", "two"); try put(f, "covers/1002.jpg", "new")
        UserDefaults.standard.set("now", forKey: "studio.bench.choice"); UserDefaults.standard.set(1, forKey: "studio.bench.later")
        daily.start(lib, after: 1000, every: 1000)

        lib.load("1003", to: 1); lib.units[0].playPause()
        daily.restore(old, in: lib) { true }
        f.check("not while a deck plays", daily.issue == "Unavailable while decks play or tasks run" && DailyBackup.finish(f.folder) == nil, daily.issue)
        lib.units[0].pause()
        daily.restore(old, in: lib) { false }
        f.check("if the app cannot restart nothing waits", !daily.issue.isEmpty && DailyBackup.finish(f.folder) == nil)
        var asked = 0
        daily.restore(old, in: lib) { asked += 1; return true }
        f.check("until it starts again nothing changes", asked == 1 && lib.tracks["1001"]!.rating == 5 && f.file("covers/1001.jpg") == Data("two".utf8))
        let said = DailyBackup.finish(f.folder, noon.addingTimeInterval(86_400)) ?? ""
        f.check("then it says what it did", said.hasPrefix("Backup restored · yesterday, "), said)
        let then = try f.library()
        f.check("changes and playlists are back", then.tracks["1001"]!.rating == 3 && then.tracks["1002"]!.rating == 0 && then.custom.map(\.name) == ["Mine"], "\(then.tracks["1001"]!.rating) \(then.custom.map(\.name))")
        f.check("covers too", f.file("covers/1001.jpg") == Data("one".utf8) && f.file("covers/1002.jpg") == nil)
        f.check("and settings", UserDefaults.standard.string(forKey: "studio.bench.choice") == "then" && UserDefaults.standard.object(forKey: "studio.bench.later") == nil)
        f.check("once", DailyBackup.finish(f.folder) == nil)
        f.check("what was there is a backup now", names(f).count == 2 && names(f)[0].hasPrefix("2026-10-06"), "\(names(f))")
        daily.start(then, after: 1000, every: 1000)
        daily.restore(names(f)[0], in: then) { true }
        _ = DailyBackup.finish(f.folder, noon.addingTimeInterval(90_000))
        let again = try f.library()
        f.check("so the way back works as well", again.tracks["1001"]!.rating == 5 && again.tracks["1002"]!.rating == 1 && again.custom.isEmpty && f.file("covers/1002.jpg") == Data("new".utf8) && UserDefaults.standard.string(forKey: "studio.bench.choice") == "now")
        check(daily, f, noon.addingTimeInterval(20 * 86_400))
        f.check("a day later it goes on as usual", daily.issue.isEmpty && names(f).allSatisfy { !$0.hasPrefix(".") } && names(f).count >= 3, "\(names(f))")

        let bare = f.folder.appendingPathComponent("Backups/2026-01-02 03.04.05")
        try files.createDirectory(at: bare, withIntermediateDirectories: true)
        try files.copyItem(at: f.folder.appendingPathComponent("Backups/\(old)/changes.json"), to: bare.appendingPathComponent("changes.json"))
        daily.restore(bare.lastPathComponent, in: again) { true }
        _ = DailyBackup.finish(f.folder, noon.addingTimeInterval(21 * 86_400))
        let early = try f.library()
        f.check("a backup from an older version restores what it has", early.tracks["1001"]!.rating == 3 && f.file("covers/1002.jpg") == Data("new".utf8) && UserDefaults.standard.string(forKey: "studio.bench.choice") == "now")
    }

    static func stamp(_ n: Int) -> String { SettingsBackup.stamp.string(from: noon.addingTimeInterval(Double(n))) }
    static func make(_ data: URL) -> Never {
        let from = SettingsBackup(folder: data).all.count
        print("goes")
        for n in 0... { _ = Keep.ask("make", data, name: stamp(from + n), settings: "x") }
        exit(0)
    }
    static func restore(_ data: URL, _ a: String, _ b: String) -> Never {
        print("goes")
        for n in 0... {
            _ = Keep.ask("begin", data, name: n % 2 == 0 ? a : b)
            _ = Keep.ask("finish", data, name: stamp(100_000 + n), settings: "x")
            _ = Keep.ask("done", data)
        }
        exit(0)
    }
    static func child(_ words: [String], _ wait: Int) throws {
        let run = Process(), pipe = Pipe()
        run.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        run.arguments = ["--preview"] + words
        run.standardOutput = pipe
        try run.run()
        _ = pipe.fileHandleForReading.availableData
        usleep(UInt32(wait))
        kill(run.processIdentifier, SIGKILL)
        run.waitUntilExit()
    }

    @MainActor static func killed(_ f: Fixture) throws {
        let home = f.folder.appendingPathComponent("Backups")
        func fill(_ text: String) throws {
            for n in 0..<30 { try put(f, "covers/\(n).jpg", String(repeating: text, count: 3000)) }
            for name in ["changes.json", "playlists.json", "smart-lists.json", "taglist.json"] { try put(f, name, "[]" + String(repeating: text == "a" ? " " : "\n", count: 5000)) }
        }
        func state(_ folder: URL) -> Set<String> { Set(tree(folder).filter { $0.hasPrefix("covers/") || ["playlists.json", "smart-lists.json"].contains($0) }.map { path in
            let bytes = (try? Data(contentsOf: folder.appendingPathComponent(path))) ?? Data()
            return bytes.count == 3000 ? String(decoding: bytes.prefix(1), as: UTF8.self) : bytes.count == 5002 ? (bytes.last == 32 ? "a" : "b") : "torn \(path) \(bytes.count)"
        }) }
        for name in ["one.wav", "two.wav"] { try files.removeItem(at: f.folder.appendingPathComponent(name)) }
        try fill("a")
        var drafts = 0
        for round in 0..<40 {
            try child(["make", f.folder.path], 1000 + round * 733 % 12_000)
            drafts += try files.contentsOfDirectory(atPath: home.path).filter { $0.hasPrefix(".draft") }.count
        }
        let all = SettingsBackup(folder: f.folder).all.map(\.url)
        let broken = all.filter { tree($0).count != 36 || state($0) != ["a"] }
        f.check("killed in the middle of a backup, forty times", drafts > 0 && !all.isEmpty && broken.isEmpty, "\(all.count) made, \(drafts) drafts, broken \(broken.prefix(3).map { ($0.lastPathComponent, tree($0).count) })")
        print("     backups", all.count, "cut off", drafts)
        _ = Keep.ask("make", f.folder, name: stamp(90_000), settings: "x")
        f.check("the next one clears the rest", try files.contentsOfDirectory(atPath: home.path).allSatisfy { !$0.hasPrefix(".") })

        let a = stamp(90_000)
        for name in names(f) where name != a { try files.removeItem(at: home.appendingPathComponent(name)) }
        try fill("b")
        let b = stamp(90_001)
        _ = Keep.ask("make", f.folder, name: b, settings: "x")
        var mixed = 0, wrong = [String]()
        for round in 0..<40 {
            try child(["restore", f.folder.path, a, b], 1500 + round * 911 % 25_000)
            let order = (try? Data(contentsOf: f.folder.appendingPathComponent(Keep.order))).flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            if state(f.folder).count > 1 { mixed += 1 }
            _ = DailyBackup.finish(f.folder, noon.addingTimeInterval(500_000))
            let now = state(f.folder)
            if now.count != 1 || (order?["name"] as? String).map({ now != [$0 == a ? "a" : "b"] }) == true || tree(f.folder).contains(where: { $0.contains("-back") }) { wrong.append("\(round) \(now)") }
            for name in names(f) where name != a && name != b { try files.removeItem(at: home.appendingPathComponent(name)) }
        }
        f.check("killed in the middle of a restore, forty times", wrong.isEmpty, "\(wrong)")
        print("     found half restored and finished at the next start:", mixed)
    }

    @MainActor static func cost(_ f: Fixture) throws {
        let lib = try f.library(), daily = DailyBackup()
        lib.patchInfo(id: "1001") { $0.rating = 3 }
        try put(f, "review.json", "[\"" + String(repeating: "x", count: 30_000_000) + "\"]")
        for n in 0..<400 { try put(f, "covers/\(n).jpg", String(repeating: "\(n)", count: 90_000)) }
        for name in ["one.wav", "two.wav"] { try files.removeItem(at: f.folder.appendingPathComponent(name)) }
        daily.start(lib, after: 1000, every: 1000)
        var main = Stat(), whole = Stat(), still = Stat()
        for n in 0..<8 {
            lib.patchInfo(id: "1001") { $0.rating = n % 5 + 1 }
            let at = noon.addingTimeInterval(Double(n) * 86_400), runs = daily.runs, from = now(), c = cpu()
            daily.check(at)
            main.add(cpu() - c)
            f.wait(20) { daily.runs > runs }
            whole.add(now() - from)
        }
        for n in 8..<16 {
            let at = noon.addingTimeInterval(Double(n) * 86_400), runs = daily.runs, from = now()
            daily.check(at)
            f.wait(20) { daily.runs > runs }
            still.add(now() - from)
        }
        let free = { ((try? files.attributesOfFileSystem(forPath: f.folder.path))?[.systemFreeSize] as? Int) ?? 0 }
        let before = free()
        let made = try SettingsBackup(folder: f.folder).make(at: noon.addingTimeInterval(100 * 86_400)), taken = before - free(), inside = tree(made)
        let size = inside.reduce(0) { $0 + (((try? files.attributesOfItem(atPath: made.appendingPathComponent($1).path))?[.size] as? Int) ?? 0) }
        print(String(format: "     %.0f MB in %d files: main thread %.2f ms, whole backup %.0f ms, nothing changed %.0f ms, disk %.1f MB", Double(size) / 1e6, inside.count, main.at(0.5), whole.at(0.5), still.at(0.5), Double(taken) / 1e6))
        f.check("next to nothing for the main thread", main.at(0.5) < 4, main.line)
        f.check("no new one when nothing changed", names(f).count == 9, "\(names(f).count)")
    }

    @MainActor static func sees(_ d: Stand, _ text: String) -> Bool {
        var hit = false
        func said(_ o: NSObject, _ name: String) -> String? {
            let s = NSSelectorFromString(name)
            return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() as? String : nil
        }
        func walk(_ e: Any, _ depth: Int) {
            guard !hit, depth < 80, let o = e as? NSObject else { return }
            if ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"].contains(where: { [text, text.capitals].contains(said(o, $0)) }) { hit = true; return }
            let s = NSSelectorFromString("accessibilityChildren")
            guard o.responds(to: s), let list = o.perform(s)?.takeUnretainedValue() as? [Any] else { return }
            for c in list { walk(c, depth + 1) }
        }
        walk(d.rig.root, 0)
        return hit
    }

    @MainActor static func pictures(_ f: Fixture, _ out: String) throws {
        let lib = try f.library(), daily = DailyBackup.shared
        lib.patchInfo(id: "1001") { $0.rating = 3 }
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        d.open(.data, wait: 0.6)
        d.shot(out, "none")
        d.expect("no backup yet", sees(d, "No backup yet") && !sees(d, "Restore…"))
        for day in [0, 1, 2, 9] { _ = try SettingsBackup(folder: f.folder).make(at: Calendar.current.date(bySettingHour: 12, minute: 7, second: 0, of: Date().addingTimeInterval(-86_400 * Double(day)))!) }
        d.press("Decks"); d.open(.data, wait: 0.6)
        d.shot(out, "data")
        let last = "Last backup " + SettingsBackup.when(daily.last ?? .distantPast)
        d.expect("the row says when", sees(d, last) && sees(d, "Restore…"), last)
        d.expect("nothing is cut", d.cut().isEmpty, "\(d.cut())")
        try files.setAttributes([.posixPermissions: 0], ofItemAtPath: f.folder.appendingPathComponent("changes.json").path)
        daily.save(f.folder); d.pump(0.6)
        d.shot(out, "failed")
        d.expect("a failure has its line", !daily.issue.isEmpty && sees(d, daily.issue), daily.issue)
        try files.setAttributes([.posixPermissions: 0o600], ofItemAtPath: f.folder.appendingPathComponent("changes.json").path)
        d.press("Back up now", wait: 0.6)
        d.expect("Back up now", daily.issue.isEmpty && names(f).count == 5, "\(names(f)) \(daily.issue)")
        let menu = Picture(titles: SettingsBackup(folder: f.folder).all.map { SettingsBackup.when($0.date).prefix(1).uppercased() + SettingsBackup.when($0.date).dropFirst() })
        let rig = Rig(menu.preferredColorScheme(.dark), NSHostingView(rootView: menu).fittingSize)
        rig.settle(6)
        let rep = rig.root.bitmapImageRepForCachingDisplay(in: rig.root.bounds)!
        rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
        try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out + "-menu.png"))
        let alert = NSAlert()
        alert.messageText = "Go back to \(SettingsBackup.when(SettingsBackup(folder: f.folder).all[2].date))?"
        alert.informativeText = SettingsData.warning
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
        f.check("the pictures", d.failed == 0)
    }
}
