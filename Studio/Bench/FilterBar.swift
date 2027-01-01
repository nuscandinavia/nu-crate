import AppKit
import SwiftUI
import StudioKit

@MainActor var front: NSWindow?
@MainActor var home: NSWindow?

extension NSWindow {
    @objc func benchOrder(_ mode: NSWindow.OrderingMode, relativeTo other: Int) { benchAlpha(0); benchOrder(mode, relativeTo: other) }
    @objc func benchAlpha(_ value: CGFloat) { benchAlpha(0) }
    @objc func benchKey() -> Bool { self === front }
    @objc func benchMain() -> Bool { self === home }
}
extension NSApplication {
    @objc func benchKeyWindow() -> NSWindow? { front }
    @objc func benchMainWindow() -> NSWindow? { home }
}
func swap(_ type: AnyClass, _ a: Selector, _ b: Selector) {
    guard let x = class_getInstanceMethod(type, a), let y = class_getInstanceMethod(type, b) else { print("no", a); return }
    method_exchangeImplementations(x, y)
}

@MainActor final class Desk {
    let app = NSApplication.shared
    let lib: Library
    let window: NSWindow
    let folder: URL
    private var number = 0
    var failed = 0

    init(_ size: NSSize) throws {
        folder = try Desk.room()
        lib = try Library(data: folder)
        lib.choose("all")
        window = NSWindow(contentRect: NSRect(origin: NSPoint(x: -30000, y: -30000), size: size), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        home = window
        front = window
        let host = NSHostingView(rootView: StudioHome(lib: lib))
        host.safeAreaRegions = []
        window.contentView = host
        window.setContentSize(size)
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.makeKeyAndOrderFront(nil)
        window.becomeKey()
        let keys = SplitKeys(), lib = lib
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp]) { event in
            MainActor.assumeIsolated { keys.handle(event, lib) } ? nil : event
        }
        _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        pump(1.5)
    }
    static func room() throws -> URL {
        let disk = FileManager.default, from = studioURL("Data"), folder = disk.temporaryDirectory.appendingPathComponent("nu-filter-\(getpid())")
        try disk.createDirectory(at: folder, withIntermediateDirectories: true)
        for name in ["catalog.json", "catalog.source.json", "intervals.json", "changes.json", "order.bin", "sets.json"] where disk.fileExists(atPath: from.appendingPathComponent(name).path) {
            try disk.copyItem(at: from.appendingPathComponent(name), to: folder.appendingPathComponent(name))
        }
        let catalog = try JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent("catalog.json"))) as! [String: Any]
        let songs = catalog["tracks"] as! [[String: Any]], lists = catalog["lists"] as? [[String: Any]] ?? []
        func text(_ item: [String: Any], _ name: String) -> String { item[name] as? String ?? "" }
        func number(_ item: [String: Any], _ name: String) -> Double { (item[name] as? NSNumber)?.doubleValue ?? 0 }
        let rows: [[Any]] = songs.map { song in
            let words = [text(song, "title"), text(song, "artist"), "", "", "", "", text(song, "genre"), text(song, "label"), text(song, "key"), text(song, "comment"), "", "", ""]
            let numbers = [Int((number(song, "bpm") * 100).rounded()), Int(number(song, "duration")), Int(number(song, "rating")), Int(number(song, "color")), 0, 0]
            return [text(song, "id"), words, numbers, ["", "", text(song, "released")], [Int]()]
        }
        let shelves: [[Any]] = lists.filter { number($0, "kind") != 4 }.map { [text($0, "id"), text($0, "name"), text($0, "parent"), Int(number($0, "order")), Int(number($0, "kind")), ""] }
        let file: [String: Any] = ["version": 1, "tracks": rows, "tags": [[Any]](), "colors": (1...8).map { [$0, "\($0)"] as [Any] }, "keys": Set(songs.map { text($0, "key") }).sorted(), "lists": shelves, "taken": [String]()]
        try JSONSerialization.data(withJSONObject: file).write(to: folder.appendingPathComponent("smart.json"))
        return folder
    }
    func pump(_ t: Double = 0.2) {
        let end = Date().addingTimeInterval(t)
        while Date() < end {
            if let e = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { app.sendEvent(e) }
            if front !== top { front = top }
            CATransaction.flush()
        }
    }
    var top: NSWindow { window.attachedSheet ?? window }
    func view<V: NSView>(_ type: V.Type) -> V? {
        func walk(_ v: NSView) -> V? { v as? V ?? v.subviews.lazy.compactMap(walk).first }
        return window.contentView.flatMap(walk)
    }
    var canvas: FilterCanvasView? { view(FilterCanvasView.self) }
    var pane: BrowserPane { view(BrowserPane.self)! }

    func event(_ type: NSEvent.EventType, _ at: NSPoint, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
        if type == .leftMouseDown { number += 1 }
        return NSEvent.mouseEvent(with: type, location: at, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                  context: nil, eventNumber: number, clickCount: 1, pressure: type == .leftMouseUp || type == .mouseMoved ? 0 : 1)!
    }
    func send(_ type: NSEvent.EventType, _ at: NSPoint, _ flags: NSEvent.ModifierFlags = []) { app.postEvent(event(type, at, flags), atStart: false) }
    func click(_ at: NSPoint, _ flags: NSEvent.ModifierFlags = []) { send(.leftMouseDown, at, flags); send(.leftMouseUp, at, flags); pump(0.25) }
    func drag(_ from: NSPoint, _ to: NSPoint, steps: Int = 12, drop: Bool = true) {
        send(.leftMouseDown, from)
        for n in 1...steps { send(.leftMouseDragged, NSPoint(x: from.x + (to.x - from.x) * CGFloat(n) / CGFloat(steps), y: from.y + (to.y - from.y) * CGFloat(n) / CGFloat(steps))) }
        pump(drop ? 0.25 : 1)
        if drop { send(.leftMouseUp, to); pump(0.25) }
    }
    func hover(_ at: NSPoint) {
        canvas?.mouseMoved(with: event(.mouseMoved, at))
        pump(0.1)
    }
    func bpm(_ value: Int, _ y: CGFloat = 26) -> NSPoint {
        let canvas = canvas!, chart = canvas.shape.chart
        let cell = lib.quick.cells.first { Int($0.bpm) >= value } ?? lib.quick.cells.last!
        return canvas.convert(NSPoint(x: chart.minX + CGFloat(cell.from + cell.to) / 2 * chart.width, y: y), to: nil)
    }
    func key(_ code: Int) -> NSPoint {
        let canvas = canvas!, shape = canvas.shape
        return canvas.convert(NSPoint(x: shape.keys.minX + (CGFloat((code - 1) % 12) + 0.5) * shape.key, y: code > 12 ? 36 : 8), to: nil)
    }
    func star(_ n: Int) -> NSPoint { canvas!.convert(NSPoint(x: canvas!.shape.stars.minX + (CGFloat(n) - 0.5) * canvas!.shape.star, y: 22), to: nil) }
    func dot(_ color: Int) -> NSPoint {
        let canvas = canvas!, shape = canvas.shape, n = FilterCanvasView.strip.firstIndex(of: color)!, across = 8 / shape.lines
        return canvas.convert(NSPoint(x: shape.dots.minX + (CGFloat(n % across) + 0.5) * shape.dot, y: shape.lines == 1 ? 22 : n < across ? 12 : 32), to: nil)
    }
    func cross(_ part: QuickPart) -> NSPoint { let area = canvas!.shape.gap(after: part)!; return canvas!.convert(NSPoint(x: area.midX, y: area.midY), to: nil) }
    func cell(_ row: Int, _ column: BrowserColumn) -> NSPoint {
        let rows = pane.rows, high = CGFloat(RowSize.height)
        let area = rows.spans!.rect(column, height: high)!
        return rows.convert(NSPoint(x: area.minX + min(20, area.width / 2), y: CGFloat(row) * high + high / 2), to: nil)
    }
    func press(_ text: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            app.postEvent(NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: top.windowNumber,
                                           context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)!, atStart: false)
        }
        pump(0.3)
    }
    func escape() { press("\u{1b}", 53) }
    var typing: NSTextView? { window.firstResponder as? NSTextView }
    func type(_ text: String) { typing?.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0)); pump(0.25) }

    func enter() {
        guard let editor = typing, let field = editor.delegate as? NSTextField else { return }
        if field.delegate?.control?(field, textView: editor, doCommandBy: #selector(NSResponder.insertNewline(_:))) != true { editor.insertNewline(nil) }
        pump(0.3)
    }

    private func text(_ o: NSObject, _ name: String) -> String? {
        let s = NSSelectorFromString(name)
        return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() as? String : nil
    }
    func nodes() -> [NSObject] {
        var out = [NSObject]()
        func walk(_ e: Any, _ depth: Int) {
            guard depth < 80, let o = e as? NSObject else { return }
            out.append(o)
            let s = NSSelectorFromString("accessibilityChildren")
            guard o.responds(to: s), let list = o.perform(s)?.takeUnretainedValue() as? [Any] else { return }
            for c in list { walk(c, depth + 1) }
        }
        if let view = top.contentView { walk(view, 0) }
        return out
    }
    func find(_ label: String, starts: Bool = false) -> NSObject? {
        nodes().first { o in ["accessibilityLabel", "accessibilityTitle"].contains { name in text(o, name).map { starts ? $0.hasPrefix(label) : $0 == label } == true } }
    }
    func says(_ words: String) -> Bool { nodes().contains { o in ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"].contains { text(o, $0)?.contains(words) == true } } }
    func area(_ label: String, starts: Bool = false) -> NSRect? {
        guard let hit = find(label, starts: starts) else { return nil }
        typealias Frame = @convention(c) (NSObject, Selector) -> NSRect
        let s = NSSelectorFromString("accessibilityFrame")
        return top.convertFromScreen(unsafeBitCast(hit.method(for: s), to: Frame.self)(hit, s))
    }
    func click(on label: String, starts: Bool = false) {
        guard let area = area(label, starts: starts) else { return expect("find \(label)", false) }
        click(NSPoint(x: area.midX, y: area.midY))
    }
    func shot(_ out: String, _ name: String) {
        pump(0.4)
        guard let view = top.contentView else { return }
        let size = view.bounds.size
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * 2, pixelsHigh: Int(size.height) * 2, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        rep.size = size
        view.cacheDisplay(in: view.bounds, to: rep)
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        if top === window, let canvas, let bar = canvas.superview {
            let near = canvas.convert(bar.bounds, to: nil), y = Int((size.height - near.maxY - 62) * 2)
            if let part = rep.cgImage?.cropping(to: CGRect(x: 0, y: max(0, y), width: rep.pixelsWide, height: 420)) {
                try! NSBitmapImageRep(cgImage: part).representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name)-bar.png"))
            }
        }
        print("wrote", name, Int(size.width), Int(size.height))
    }
    func expect(_ name: String, _ pass: Bool, _ note: @autoclosure () -> String = "") {
        if !pass { failed += 1 }
        print(pass ? "ok  " : "FAIL", name, note())
    }
    func plain(_ filter: QuickFilter, halves: Bool = true, in ids: [String]? = nil) -> Int {
        let spec = filter.spec
        return (ids ?? lib.allIDs).reduce(0) { count, id in
            guard let song = lib.tracks[id] else { return count + (filter.on ? 0 : 1) }
            let near = { (bpm: Double) in (Double(spec.low)...Double(spec.high)).contains(bpm.rounded()) }
            let tempo = spec.low == 0 || song.bpm > 0 && (near(song.bpm) || halves && (near(song.bpm * 2) || near(Double(Int((song.bpm * 100).rounded()) / 2) / 100)))
            let key = Int(MatchPool.code(song.key))
            let fits = tempo && (spec.keys == 0 || spec.keys >> UInt32(key) & 1 == 1) && (spec.ratings == 0 || spec.ratings >> UInt8(song.rating) & 1 == 1)
                && (spec.colors == 0 || spec.colors >> UInt16(song.color) & 1 == 1) && (filter.genres.isEmpty || filter.genres.contains(song.genre))
            return count + (fits ? 1 : 0)
        }
    }
    func agrees(_ name: String) {
        let want = plain(lib.quick.now, halves: lib.quick.halves)
        expect(name, lib.rows.count == want && lib.entries.count == want && lib.quick.counts.left == want, "\(lib.sieve) \(lib.rows.count) of \(want)")
    }
}

@main enum FilterBench {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        swap(NSWindow.self, NSSelectorFromString("orderWindow:relativeTo:"), #selector(NSWindow.benchOrder(_:relativeTo:)))
        swap(NSWindow.self, NSSelectorFromString("setAlphaValue:"), #selector(NSWindow.benchAlpha(_:)))
        swap(NSWindow.self, NSSelectorFromString("isKeyWindow"), #selector(NSWindow.benchKey))
        swap(NSWindow.self, NSSelectorFromString("isMainWindow"), #selector(NSWindow.benchMain))
        swap(NSApplication.self, NSSelectorFromString("keyWindow"), #selector(NSApplication.benchKeyWindow))
        swap(NSApplication.self, NSSelectorFromString("mainWindow"), #selector(NSApplication.benchMainWindow))
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        let out = words.first ?? NSTemporaryDirectory() + "filter", quickly = words.contains("shots")
        let s = try Desk(NSSize(width: 1480, height: 946)), lib = s.lib, quick = lib.quick
        let all = lib.allIDs.count
        for deck in lib.units.prefix(2) { deck.pause() }

        func speed() {
            var drag = Stat(), alone = Stat(), frame = Stat()
            let order = quick.cells.map { Int($0.bpm) }.filter { (100...180).contains($0) }
            quick.begin()
            for n in 0..<160 {
                let to = order[(n * 7) % order.count]
                let c = cpu()
                time(&alone) { quick.drag(.bpm, 128, to) }
                let a = now()
                s.window.contentView!.layoutSubtreeIfNeeded()
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.0005))
                CATransaction.flush()
                frame.add(now() - a)
                drag.add(cpu() - c)
            }
            quick.finish()
            report("drag step, filter, counts and rows", alone)
            report("drag step, screen update after it", frame)
            report("drag step, all processor time", drag)
            var look = Stat(), sift = Stat()
            for n in 0..<200 { time(&look) { quick.look(quick.result(.bpm, order[n % order.count])) } }
            report("hover, count of one choice", look)
            let entries = lib.allIDs.enumerated().map { BrowserEntry(track: $0.element, position: $0.offset) }
            time(&sift) { _ = quick.sift(entries) }
            for _ in 0..<200 { time(&sift) { _ = quick.sift(entries, fresh: false) } }
            report("\(entries.count) songs, filter, counts and list", sift)
            var open = Stat()
            quick.clear(); s.pump()
            for _ in 0..<20 { quick.open = false; s.pump(0.05); time(&open) { quick.open = true; s.window.contentView!.layoutSubtreeIfNeeded(); CATransaction.flush() } }
            report("open the bar", open)
            var edit = Stat()
            for n in 0..<20 { time(&edit) { lib.patchInfo(ids: [lib.allIDs[n]]) { $0.rating = $0.rating == 5 ? 4 : 5 } } }
            report("edit a song with the bar open", edit)
        }
        if words.contains("speed") {
            quick.open = true; s.pump(0.5); speed()
            saved.removePersistentDomain(forName: domain)
            try? FileManager.default.removeItem(at: s.folder)
            exit(0)
        }

        let bare = s.pane.convert(s.pane.bounds, to: nil).maxY
        s.expect("closed at the start, no room, no work", !quick.open && s.canvas == nil && quick.counts.rows == 0 && lib.rows.count == all)
        s.shot(out, "1-closed")
        s.press("E", 14, [.command, .shift])
        s.expect("⇧⌘E opens it", quick.open && s.canvas != nil)
        let lower = s.pane.convert(s.pane.bounds, to: nil).maxY
        s.expect("one row of 44 pt and a line", abs(bare - lower - 45) < 0.6, "\(bare - lower)")
        s.expect("nothing takes the keyboard", s.typing == nil)
        s.expect("the bar counts the whole list", quick.counts.rows == all && quick.counts.left == all && lib.rows.count == all && quick.cells.count > 60, "\(quick.cells.count) tempos")
        s.shot(out, "2-open")

        s.hover(s.bpm(174))
        let promise = quick.glance.shown
        s.shot(out, "3-hover")
        s.expect("hovering says what a press would leave", promise != nil && lib.rows.count == all && s.says(promise.map { "\($0.words) · " } ?? "?"), "\(String(describing: promise))")
        s.click(s.bpm(174))
        let hill = quick.now.spec
        s.expect("one press takes the hill", hill.low < 174 && hill.high > 174 && lib.rows.count == promise?.count, "\(hill.low) to \(hill.high), \(lib.rows.count)")
        s.agrees("the hill is right")
        s.expect("the title counts along", s.says("\(Region.spaced(String(lib.rows.count))) of \(Region.spaced(String(all))) tracks"))
        s.shot(out, "4-bpm-hill")
        s.click(s.bpm(174)); s.expect("a second press takes only 174", quick.now.spec.low == 174 && quick.now.spec.high == 174); s.agrees("only 174 is right")
        s.click(s.bpm(174)); s.expect("a third press lets go", !quick.active && lib.rows.count == all)

        s.drag(s.bpm(120), s.bpm(136))
        s.expect("a drag takes the range", quick.now.spec.low == 120 && quick.now.spec.high >= 135, "\(quick.now.spec)"); s.agrees("the range is right")
        s.shot(out, "5-bpm-drag")
        let high = Int(quick.now.spec.high)
        let edge = s.canvas!.convert(NSPoint(x: s.canvas!.shape.chart.minX + CGFloat(quick.cells.last { Int($0.bpm) <= high }!.to) * s.canvas!.shape.chart.width - 1, y: 26), to: nil)
        s.drag(edge, s.bpm(150)); s.expect("a drag on its edge moves that edge", quick.now.spec.low == 120 && quick.now.spec.high == 150, "\(quick.now.spec)")
        s.click(NSPoint(x: s.canvas!.convert(NSPoint(x: 5, y: 22), to: nil).x, y: s.bpm(174).y)); s.expect("half and double time go off", !quick.halves); s.agrees("the range without half and double")
        s.click(NSPoint(x: s.canvas!.convert(NSPoint(x: 5, y: 22), to: nil).x, y: s.bpm(174).y)); s.expect("and on", quick.halves)
        s.click(s.cross(.bpm)); s.expect("one press clears one filter", !quick.active)

        s.click(s.key(8)); s.expect("a key brings its neighbors", QuickBar.center(quick.now.spec.keys) == 8, lib.sieve.joined()); s.agrees("8A and its neighbors")
        s.shot(out, "6-key")
        s.click(s.key(8)); s.expect("then only the key", quick.now.spec.keys == 1 << 8); s.agrees("only 8A")
        s.click(s.key(21), .command); s.expect("⌘ adds one", quick.now.spec.keys == 1 << 8 | 1 << 21)
        s.click(s.key(5)); s.click(s.key(5)); s.click(s.key(5)); s.expect("and off", !quick.active)
        s.drag(s.key(4), s.key(18)); s.expect("a drag takes both rings", quick.now.spec.keys == 0b111 << 4 | 0b111 << 16, "\(quick.now.spec.keys)"); s.agrees("six keys")
        s.click(s.cross(.key))

        s.click(s.star(4)); s.expect("4 stars and up", lib.sieve == ["4★+"]); s.agrees("4 and up")
        s.shot(out, "7-rating")
        s.click(s.star(4)); s.expect("exactly 4", lib.sieve == ["4★"]); s.agrees("exactly 4")
        s.drag(s.star(5), s.star(2)); s.expect("the stars slide", lib.sieve == ["2★+"], "\(lib.sieve)")
        let two = "2, 7"
        s.click(s.dot(2)); s.click(s.dot(7)); s.expect("two colors", lib.sieve.last == two, "\(lib.sieve)"); s.agrees("stars and colors")
        s.shot(out, "8-color")
        s.click(s.bpm(174)); quick.toggle("DNB"); s.pump(); s.agrees("tempo, stars, colors and genre together")
        s.shot(out, "9-all")
        let last = quick.now, summary = lib.sieve
        s.press("E", 14, [.command, .shift])
        s.expect("folded it still filters and says so", !quick.open && s.canvas == nil && quick.now == last && s.says(summary.joined(separator: ", ")), summary.joined(separator: " · "))
        s.shot(out, "10-folded")
        s.click(on: "Clear all filters"); s.expect("one press clears all", !quick.active && lib.rows.count == all)

        s.press("E", 14, [.command, .shift])
        lib.quick.recall(); s.pump(); s.expect("the last filter comes back", quick.now == last)
        lib.filterFocus = true; s.pump(); s.expect("the search field has the keyboard", s.typing != nil)
        s.escape(); s.expect("Escape 1 leaves the field", s.typing == nil && quick.active && quick.open)
        s.escape(); s.expect("Escape 2 clears the filters", !quick.active && quick.open && lib.rows.count == all)
        s.escape(); s.expect("Escape 3 folds the bar", !quick.open)
        s.escape(); s.expect("Escape 4 does nothing", !quick.open && lib.folder == "all" && lib.panel == nil)

        lib.filterFocus = true; s.pump()
        s.type("172-176")
        s.expect("a typed range filters at once", quick.now.spec.low == 172 && lib.query == "172-176" && !quick.open); s.agrees("typed range")
        s.type(" 8A 4* blue"); s.enter()
        let typed = quick.now
        s.expect("Return turns the words into filters", typed.spec.keys == 1 << 8 && typed.spec.ratings == 1 << 4 && typed.spec.colors == 1 << 7 && lib.query.isEmpty && quick.open && s.typing == nil, "\(lib.sieve) “\(lib.query)”")
        s.agrees("typed filters")
        s.shot(out, "11-typed")
        s.escape()
        lib.filterFocus = true; s.pump(); s.type("blue monday"); s.enter(); s.expect("a title stays a title", !quick.active && lib.query == "blue monday")
        lib.query = ""; lib.filterFocus = false; s.pump()

        let row = lib.entries.firstIndex { lib.tracks[$0.track].map { $0.key == "8A" && $0.bpm == 174 } == true }!
        lib.select(lib.entries[row]); s.pump()
        let song = lib.entries[row]
        for (column, part) in [(BrowserColumn.bpm, QuickPart.bpm), (.key, .key)] {
            s.click(s.cell(lib.selectedIndex!, column), .option)
            s.expect("⌥-click on \(part.name) filters for it", quick.now.has(part) && lib.entries[lib.selectedIndex!] == song, "\(lib.sieve)")
        }
        s.agrees("more like this")
        s.shot(out, "12-like")
        s.expect("the song stays selected and in sight", s.pane.rows.visibleRect.contains(NSPoint(x: 100, y: (CGFloat(lib.selectedIndex!) + 0.5) * CGFloat(RowSize.height))))
        s.click(s.key(2)); s.expect("a hidden selection moves to a neighbor", lib.selectedIndex != nil && lib.entries[lib.selectedIndex!] != song)
        s.escape(); s.expect("and comes back with the song", lib.selectedIndex.map { lib.entries[$0] } == song)

        let fast = lib.allIDs.first { lib.tracks[$0].map { $0.key == "8A" && $0.bpm == 174 && FileManager.default.fileExists(atPath: $0.path) } == true }
        let slow = lib.allIDs.first { lib.tracks[$0].map { $0.key == "2A" && $0.bpm == 140 && FileManager.default.fileExists(atPath: $0.path) } == true }
        if let fast, let slow {
            lib.load(fast, to: 1); lib.load(slow, to: 2); s.pump(1)
            if !lib.units[0].isMaster { lib.units[0].setMaster(); s.pump(0.5) }
            s.click(on: "Fits deck")
            s.expect("one press fits the deck", quick.now.spec.low == 164 && quick.now.spec.high == 184 && QuickBar.center(quick.now.spec.keys) == 8 && lib.sieve == ["Fits deck"], "\(quick.now.spec) \(lib.sieve)")
            s.agrees("what fits")
            s.shot(out, "13-fits")
            lib.units[1].setMaster(); s.pump(0.6)
            s.expect("it follows the master", quick.now.spec.low == 132 && quick.now.spec.high == 148 && QuickBar.center(quick.now.spec.keys) == 2, "\(quick.now.spec)"); s.agrees("what fits now")
            let other = lib.lists.first { $0.kind == 0 && $0.ids.count > 40 && $0.ids.count < 400 }!
            lib.choose(other.id); s.pump(0.4)
            s.expect("and goes along to another list", quick.now.spec.low == 132 && quick.follows.count == 2 && lib.rows.count == s.plain(quick.now, in: other.ids), "\(lib.rows.count)")
            s.click(s.star(3)); s.expect("another filter beside it", quick.follows.count == 2 && quick.now.has(.rating))
            s.click(s.key(5)); s.expect("a key by hand lets go of the deck's key only", quick.follows == [.bpm], "\(lib.sieve)")
            s.shot(out, "14-playlist")
            lib.choose("all"); s.pump(0.3)
            s.expect("stars and key belong to the list", !quick.now.has(.rating) && !quick.now.has(.key) && quick.now.has(.bpm))
            s.click(on: "Fits deck"); s.expect("a second press lets go", !quick.active && !quick.fitted)
            lib.choose(other.id); s.pump(0.3); s.expect("which keeps its own", quick.now.has(.rating) && quick.now.has(.key)); s.escape()
            s.shot(out, "15-playlist-open")
            lib.choose("all"); s.pump(0.3)
        } else { s.expect("songs for the decks", false) }

        s.click(s.star(4)); s.click(s.star(4))
        let there = lib.entries.count, at = min(3, there - 1)
        lib.select(lib.entries[at]); s.pump()
        let gone = lib.entries[at], next = lib.entries[at + 1]
        lib.patchInfo(ids: [gone.track]) { $0.rating = 3 }; s.pump(0.3)
        s.expect("a song that no longer fits leaves and the next is selected", lib.entries.count == there - 1 && lib.selectedIndex.map { lib.entries[$0] } == next, "\(lib.entries.count) of \(there)")
        s.press("z", 6, .command); s.expect("⌘Z brings it back", lib.entries.count == there && lib.tracks[gone.track]?.rating == 4)
        s.escape()

        s.click(s.bpm(174)); s.click(s.key(8)); s.click(s.star(4)); quick.flipHalves(); s.pump()
        func kept() -> Int? {
            struct Found: Decodable { let tracks: Int }
            guard let draft = SmartSheet.start, let found: Found = try? lib.smart.ask(["do": "count", "draft": SmartStore.plain(draft)]) else { return nil }
            return found.tracks
        }
        func ruled(_ spec: QuickSpec, _ genres: Set<String> = []) -> Int {
            let every = SmartSheet.start?.all ?? true
            return lib.allIDs.filter { id in
                guard let song = lib.tracks[id] else { return false }
                let spelled = spec.keys.nonzeroBitCount != 1 || !every || song.key == QuickBar.key(spec.keys.trailingZeroBitCount)
                return spelled && (spec.low == 0 || (Double(spec.low) - 0.5...Double(spec.high) + 0.5).contains(song.bpm)) && (spec.keys == 0 || spec.keys >> UInt32(MatchPool.code(song.key)) & 1 == 1)
                    && (spec.ratings == 0 || spec.ratings >> UInt8(song.rating) & 1 == 1) && (spec.colors == 0 || spec.colors >> UInt16(song.color) & 1 == 1) && (genres.isEmpty || genres.contains(song.genre))
            }.count
        }
        let hits = lib.rows.count
        lib.smartFromFilter(); s.pump(1)
        let own = ruled(quick.now.spec)
        s.expect("the editor opens with the rules", lib.panel == .smart && kept() == own && own >= hits && own < hits + 6 && s.says(trackCount(own)), "\(hits) in the list, \(own) by the rules, \(String(describing: kept()))")
        s.expect("the editor says why the rules look like this", s.says("Rekordbox has no rule for several keys"))
        s.shot(out, "16-save")
        s.expect("the name does not take the keyboard", !(s.top.firstResponder is NSTextView))
        s.escape(); s.pump(0.6); s.expect("Escape closes only the editor", lib.panel == nil && quick.active)
        s.escape(); s.pump()
        let tries: [(String, () -> Void)] = [("one tempo", { quick.press(.bpm, 174); quick.press(.bpm, 174) }), ("one key", { quick.press(.key, 8); quick.press(.key, 8) }), ("keys that mix with 1A", { quick.press(.key, 1) }),
                                             ("keys that mix with 12B", { quick.press(.key, 24); quick.press(.rating, 3) }), ("two colors", { quick.press(.color, 2); quick.press(.color, 7) }),
                                             ("colors and keys", { quick.press(.color, 2); quick.press(.color, 7); quick.press(.key, 4) }), ("two genres and a range", { quick.toggle("DNB"); quick.toggle("UKG"); quick.press(.bpm, 174) })]
        for (name, press) in tries {
            press(); lib.smartFromFilter()
            let want = ruled(quick.now.spec, quick.now.genres), got = kept()
            s.expect("saved rules find the same songs, \(name)", got == want && want > 0, "\(String(describing: got)) of \(want)")
            lib.panel = nil; quick.clear()
        }
        quick.flipHalves(); s.pump()

        s.drag(s.bpm(120), s.bpm(140), drop: false); s.expect("in the middle of a drag", quick.held != nil && quick.active)
        s.escape(); s.expect("Escape takes the drag back", !quick.active && quick.open)
        s.send(.leftMouseUp, s.bpm(140)); s.pump(); s.expect("and it stays back", !quick.active)

        lib.query = "a"; s.pump(0.3)
        let found = lib.rows.count
        s.click(s.bpm(174)); s.expect("search and filter together", lib.rows.count < found && quick.counts.rows == found && lib.query == "a")
        lib.query = ""; s.pump(0.3); s.agrees("the filter stays when the search goes")
        lib.arrange("BPM"); s.pump(0.2); s.expect("a new order keeps the filter", quick.active && zip(lib.rows, lib.rows.dropFirst()).allSatisfy { lib.tracks[$0]!.bpm <= lib.tracks[$1]!.bpm })
        lib.arrange("Order"); s.pump(0.2); s.escape()

        for (name, size, side, left, right) in [("17-small", NSSize(width: 1120, height: 730), false, 212.0, 304.0), ("18-small-panel", NSSize(width: 1120, height: 730), true, 212, 304),
                                                ("19-smallest", NSSize(width: 1120, height: 730), true, 200, 480)] {
            lib.showDecks = false
            saved.set(left, forKey: "studio.sidebarWidth"); saved.set(right, forKey: "studio.inspectorWidth")
            lib.inspector = side
            s.window.setContentSize(size); s.pump(0.5)
            let canvas = s.canvas!, pane = s.pane.convert(s.pane.bounds, to: nil)
            s.shot(out, name)
            s.click(s.bpm(174)); s.click(s.key(8)); s.click(s.star(4)); s.click(s.dot(2)); s.click(s.dot(1))
            s.expect("every part works at \(Int(pane.width)) pt", quick.now.parts.count == 4 && quick.now.spec.colors == 0b110, "\(lib.sieve) chart \(canvas.shape.chart.width), lines \(canvas.shape.lines)")
            let more = s.area("More filters")!, end = canvas.convert(canvas.bounds, to: nil)
            s.expect("nothing is cut off at \(Int(pane.width)) pt", canvas.shape.width <= canvas.bounds.width + 0.5 && more.maxX <= pane.maxX && end.maxX <= more.minX && canvas.shape.chart.width >= 60, "\(canvas.shape.width) in \(canvas.bounds.width)")
            s.shot(out, name + "-on")
            quick.open = false; s.pump(0.3); s.shot(out, name + "-folded"); quick.open = true; s.pump(0.3)
            s.escape()
        }
        let long = lib.lists.filter { $0.kind == 0 && $0.ids.count > 20 }.max { $0.name.count < $1.name.count }!
        let before = s.pane.convert(s.pane.bounds, to: nil).maxX
        lib.choose(long.id); s.pump(0.3); s.click(s.bpm(174)); s.shot(out, "21-long")
        let wall = s.pane.convert(s.pane.bounds, to: nil).maxX
        s.expect("a long name does not push the side panel out", abs(wall - before) < 0.6, "\(before) to \(wall)")
        quick.open = false; s.pump(0.3); s.shot(out, "21-long-folded"); quick.open = true; s.pump(0.3)
        s.escape(); lib.choose("all"); s.pump(0.3)
        lib.inspector = false; lib.showDecks = true
        s.window.setContentSize(NSSize(width: 1480, height: 946)); s.pump(0.5)
        saved.set(false, forKey: CueKernel.notation); s.pump(0.4); s.click(s.key(8)); s.shot(out, "20-notes"); saved.removeObject(forKey: CueKernel.notation); s.escape()

        if !quickly { speed() }
        saved.removePersistentDomain(forName: domain)
        try? FileManager.default.removeItem(at: s.folder)
        print(s.failed == 0 ? "ALL PASS" : "\(s.failed) FAILED")
        exit(s.failed == 0 ? 0 : 1)
    }
}
