import AppKit
import StudioKit
import SwiftUI

@MainActor var front: NSWindow?
@MainActor var home: NSWindow?
@MainActor var carried = 0

extension NSWindow {
    @objc func benchOrder(_ mode: NSWindow.OrderingMode, relativeTo other: Int) { benchAlpha(0); benchOrder(mode, relativeTo: other) }
    @objc func benchAlpha(_ value: CGFloat) { benchAlpha(0) }
    @objc func benchKey() -> Bool { self === front }
    @objc func benchMain() -> Bool { self === home }
    @objc func benchDrag(_ event: NSEvent) { carried += 1 }
    @objc func benchTake() { benchTake(); let was = front; front = self; if was !== self { was?.resignKey(); becomeKey() } }
}
extension NSWindow { @objc func benchSeen() -> NSWindow.OcclusionState { .visible }; @objc func benchHidden() -> NSWindow.OcclusionState { [] } }
extension NSApplication {
    @objc func benchKeyWindow() -> NSWindow? { front }
    @objc func benchMainWindow() -> NSWindow? { home }
    @objc func benchActive() -> Bool { true }
}
extension NSView { @objc func benchFirst(_ event: NSEvent?) -> Bool { true } }
func swap(_ type: AnyClass, _ a: Selector, _ b: Selector) {
    guard let x = class_getInstanceMethod(type, a), let y = class_getInstanceMethod(type, b) else { print("no", a); return }
    method_exchangeImplementations(x, y)
}

@main struct AboutPanelBench {
    static let names = [("Night Ferry", "Harbor Lights", 174.0, "8A", "DNB"), ("Glass Tide", "Mira Voss", 174, "9A", "DNB"), ("Paper Moons", "Kestrel", 172, "4A", "DNB"), ("Low Orbit", "Anders Holm", 174, "7B", "DNB"),
                        ("Copper Wire", "Juno Hale", 128, "11B", "HOUSE"), ("Slow Signal", "Teal & Ash", 126, "2A", "HOUSE"), ("Winter Line", "Oda Rune", 140, "5A", "140"), ("Hollow Pine", "Kestrel", 140, "6A", "140"),
                        ("First Ferry", "Harbor Lights", 174, "10A", "DNB"), ("Static Bloom", "Mira Voss", 175, "3B", "DNB"), ("Grey Coast", "Teal & Ash", 130, "1A", "UKG"), ("Long Division", "Anders Holm", 132, "12A", "UKG")]
    @MainActor static let gate = AboutGate.shared
    @MainActor static var window: NSWindow!
    @MainActor static var f: Fixture!
    @MainActor static var out = ""
    @MainActor static var number = 0
    @MainActor static var heard = [(Int, Bool)]()

    @MainActor static func pump(_ t: Double = 0.2) {
        let end = Date().addingTimeInterval(t)
        while Date() < end {
            if let e = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { NSApp.sendEvent(e) }
            CATransaction.flush()
        }
    }
    @MainActor static func key(_ text: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = [], _ kind: NSEvent.EventType = .keyDown, again: Bool = false) {
        NSApp.postEvent(NSEvent.keyEvent(with: kind, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: front!.windowNumber, context: nil,
                                         characters: text, charactersIgnoringModifiers: text, isARepeat: again, keyCode: code)!, atStart: false)
        pump(0.05)
    }
    @MainActor static func mouse(_ kind: NSEvent.EventType, _ at: NSPoint, _ count: Int = 1, in w: NSWindow? = nil) {
        if kind == .leftMouseDown { number += 1 }
        NSApp.postEvent(NSEvent.mouseEvent(with: kind, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: (w ?? window).windowNumber,
                                           context: nil, eventNumber: number, clickCount: count, pressure: kind == .leftMouseUp ? 0 : 1)!, atStart: false)
    }
    @MainActor static func click(_ at: NSPoint, _ count: Int = 1, in w: NSWindow? = nil) { mouse(.leftMouseDown, at, count, in: w); mouse(.leftMouseUp, at, count, in: w); pump(0.15) }
    @MainActor static var spot: NSPoint { let mark = gate.mark!; return mark.convert(NSPoint(x: mark.bounds.midX, y: mark.bounds.midY), to: nil) }
    @MainActor static func land() { pump(0.15); gate.stage?.advance(10); pump(0.1) }
    @MainActor static func check(_ name: String, _ ok: Bool, _ note: @autoclosure () -> String = "") { f.check(name, ok, note()) }

    @MainActor static func picture(_ view: NSView, _ scale: Int = 2) -> NSBitmapImageRep {
        view.layoutSubtreeIfNeeded()
        CATransaction.flush()
        let size = view.bounds.size
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        rep.size = size
        view.cacheDisplay(in: view.bounds, to: rep)
        return rep
    }
    static func write(_ rep: NSBitmapImageRep, _ path: String) { try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path)) }
    @MainActor static func shot(_ name: String) { write(picture(window.contentView!.superview!), "\(out)/\(name).png"); print("wrote", name) }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        out = words[0]
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        swap(NSWindow.self, NSSelectorFromString("orderWindow:relativeTo:"), #selector(NSWindow.benchOrder(_:relativeTo:)))
        swap(NSWindow.self, NSSelectorFromString("setAlphaValue:"), #selector(NSWindow.benchAlpha(_:)))
        swap(NSWindow.self, NSSelectorFromString("isKeyWindow"), #selector(NSWindow.benchKey))
        swap(NSWindow.self, NSSelectorFromString("isMainWindow"), #selector(NSWindow.benchMain))
        swap(NSWindow.self, NSSelectorFromString("makeKeyWindow"), #selector(NSWindow.benchTake))
        swap(NSWindow.self, NSSelectorFromString("performWindowDragWithEvent:"), #selector(NSWindow.benchDrag(_:)))
        swap(NSView.self, #selector(NSView.acceptsFirstMouse(for:)), #selector(NSView.benchFirst(_:)))
        swap(NSApplication.self, NSSelectorFromString("keyWindow"), #selector(NSApplication.benchKeyWindow))
        swap(NSApplication.self, NSSelectorFromString("mainWindow"), #selector(NSApplication.benchMainWindow))
        swap(NSApplication.self, NSSelectorFromString("isActive"), #selector(NSApplication.benchActive))
        Updates.shared = Updates(Updates.App(repository: "someone/nu-crate", version: "2027-01-01", build: "1", system: "15.2.0"))
        AboutStage.still = true

        f = try Fixture(names.count)
        for (n, (title, artist, bpm, key, genre)) in names.enumerated() {
            let beat = 60 / bpm, bar = { (count: Double) in 0.12 + (count - 1) * 4 * beat }
            let path = n < 2 ? try f.drums("made\(n)", 180, (0..<Int(179 / beat)).map { 0.12 + Double($0) * beat }) : f.tracks[n]["path"] as! String
            f.change("\(1000 + n)", ["title": title, "artist": artist, "bpm": bpm, "first": 0.12, "key": key, "genre": genre, "path": path, "duration": n < 2 ? 180 : 120,
                                     "hot": ["A": bar(1), "B": bar(17), "C": bar(33)], "memory": [bar(1), bar(17)]])
        }
        try f.write()
        let lib = try f.library()
        lib.choose("all")
        window = NSWindow(contentRect: NSRect(x: -30000, y: -30000, width: 1480, height: 946), styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        window.backgroundColor = .black
        window.isReleasedWhenClosed = false
        (home, front) = (window, window)
        let root = NSHostingView(rootView: StudioHome(lib: lib).ignoresSafeArea(.container, edges: .top))
        root.safeAreaRegions = []
        window.contentView = root
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        front = nil
        window.makeKeyAndOrderFront(nil)
        _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        pump(1)
        for deck in 1...2 { lib.load("\(999 + deck)", to: deck) }
        let end = Date().addingTimeInterval(12)
        while !lib.visible.allSatisfy({ $0.waveReady || $0.error != nil }), Date() < end { pump(0.1) }
        for deck in lib.visible { deck.volume = 0; deck.seek(44) }
        pump(0.5)

        KeyboardPlans.shared.tell(["ask": "open", "zk": studioURL("Profiles/Keyboard/ZK_Split_Qwerty.mappings").path, "rekordbox": studioURL("Profiles/Keyboard/rekordbox.json").path])
        let keys = SplitKeys()
        keys.spy = { heard.append(($0, $1)) }
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { event in
            nonisolated(unsafe) let one = event
            return MainActor.assumeIsolated { keys.handle(one, lib) } ? nil : event
        }
        try behaves(lib, root)
        try sizes(lib)
        live(lib)
        f.finish()
    }

    @MainActor static func behaves(_ lib: Library, _ root: NSView) throws {
        func lights() -> NSView { window.standardWindowButton(.closeButton)!.superview! }
        let frame = window.frame, places = lib.visible.map(\.id)
        check("the mark is a button by name", { () -> Bool in
            guard let mark = seek("About \(Edition.name)", in: root) else { return false }
            return mark.perform(NSSelectorFromString("accessibilityRole"))?.takeUnretainedValue() as? String == "AXButton"
        }())
        click(spot)
        check("a click on the mark opens it in the window", gate.on && gate.place == .home && gate.stage?.window === window && gate.panel == nil)
        let stage = gate.stage
        land()
        gate.open()
        pump(0.1)
        check("a second time gives the same one", gate.stage === stage && gate.on)
        check("no window buttons", lights().isHidden)
        check("it says what it shows", stage.map { stage in ["Made in Scandinavia", "2027-01-01", Edition.name].allSatisfy { says($0, in: stage) } && !says("Version", in: stage) && !says("Build", in: stage) } == true)
        check("the window stays where it was", window.frame == frame)
        click(spot)
        check("a click on the same place closes it", !gate.on)
        check("and the window is usable while it runs back", stage?.hitTest(NSPoint(x: 700, y: 400)) == nil)
        land()
        check("then nothing is left", gate.place == nil && gate.stage == nil && !lights().isHidden && lights().alphaValue == 1)

        for (name, at) in [("the large mark", NSPoint(x: 740, y: 490)), ("the black around it", NSPoint(x: 60, y: 500)), ("the window buttons", NSPoint(x: 20, y: 926))] {
            gate.open(); pump(0.1); land()
            click(at)
            check("a click on \(name) closes it", !gate.on)
            land()
        }
        click(spot); land(); click(spot, 2)
        check("a second quick click already closes it", !gate.on)
        land()
        for (name, shut) in [("a click", { click(NSPoint(x: 300, y: 300)) }), ("Escape", { key("\u{1b}", 53) })] as [(String, () -> Void)] {
            for ms in [0.0, 60, 150, 300] {
                gate.open(); pump(0.25)
                gate.stage?.advance(ms / 1000)
                let half = gate.stage?.look.dark ?? 0
                shut()
                check("\(name) \(Int(ms)) ms into the opening closes it", !gate.on && (ms > 0) == (half > 0), "\(half)")
                land()
                check("and it is gone", gate.place == nil)
            }
        }
        gate.open()
        check("even before its first frame", gate.leave() && !gate.on)
        pump(0.3); land()
        check("and nothing is left over", gate.place == nil && gate.stage == nil)
        lib.inspector = true
        gate.open(); pump(0.1); land()
        key("\u{1b}", 53); key("\u{1b}", 53, again: true); key("\u{1b}", 53, again: true); land()
        check("a held Escape goes one level", !gate.on && lib.inspector && lib.panel == nil)
        lib.inspector = false

        let plans = KeyboardPlans.shared
        let play = plans.commands.indices.first { plans.commands[$0].name.hasPrefix("play") && plans.commands[$0].deck == 1 && !plans.live($0).isEmpty }
        let start = play.flatMap { plans.live($0).compactMap { plans.codes[$0] }.first } ?? 9
        heard = []
        key(" ", start)
        check("Play is the deck's", heard.count == 1 && heard[0].1, "\(heard)")
        gate.open(); pump(0.1); land()
        key(" ", start, [], .keyUp)
        check("a held key is let go", heard.count == 2 && !heard[1].1, "\(heard)")
        gate.leave(); land()
        func code(_ name: String) -> UInt16? { plans.commands.indices.first { plans.commands[$0].name == name }.flatMap { plans.live($0).filter { !$0.contains("+") }.compactMap { plans.codes[$0] }.first } }
        for name in ["play.1", "play.2", "cue.1", "cue.2", "hotcue.a.1", "hotcue.b.1", "hotcue.a.2", "jump.back.1", "browse.down"] {
            guard let code = code(name) else { check("\(name) has a key", false); continue }
            heard = []
            key("", code); key("", code, [], .keyUp)
            let plain = heard.map { "\($0.0) \($0.1)" }
            heard = []
            gate.open(); pump(0.2); gate.stage?.advance(0.12)
            key("", code)
            let on = gate.on
            key("", code, [], .keyUp)
            check("\(name) works at once and closes it", !on && !plain.isEmpty && heard.map { "\($0.0) \($0.1)" } == plain, "\(heard) \(plain)")
            land()
        }
        heard = []
        gate.open(); pump(0.2); land()
        key("\u{7f}", 51); key("\u{7f}", 51, [], .keyUp)
        check("Delete closes it and removes nothing", !gate.on && heard.isEmpty, "\(heard)")
        land()
        let sound = lib.units.map { [$0.volume, $0.playing ? 1 : 0] as [Double] }
        gate.open(); pump(0.2); land(); gate.leave(); land()
        check("the decks are as they were", lib.units.map { [$0.volume, $0.playing ? 1 : 0] as [Double] } == sound)
        check("nothing else changed", lib.visible.map(\.id) == places && lib.panel == nil && !(window.firstResponder is NSTextView))

        carried = 0
        mouse(.leftMouseDown, spot); mouse(.leftMouseDragged, NSPoint(x: spot.x + 12, y: spot.y)); mouse(.leftMouseUp, NSPoint(x: spot.x + 12, y: spot.y)); pump(0.15)
        check("a drag on the mark moves the window", carried == 1 && !gate.on, "\(carried)")
        let beside = NSPoint(x: spot.x + 32, y: spot.y + 22)
        mouse(.leftMouseDown, beside); mouse(.leftMouseUp, beside); pump(0.15)
        check("so does the space around it", carried == 2 && !gate.on, "\(carried)")
        gate.open(); pump(0.1); land()
        mouse(.leftMouseDown, NSPoint(x: 700, y: 920)); mouse(.leftMouseDragged, NSPoint(x: 712, y: 920)); mouse(.leftMouseUp, NSPoint(x: 712, y: 920)); pump(0.15)
        check("and the top edge while it is open", carried == 3 && gate.on, "\(carried)")

        gate.stage?.advance(0); gate.leave(); gate.stage?.advance(0.1)
        let same = gate.stage
        gate.open()
        check("opened again on the way back it turns around", gate.on && gate.stage === same)
        land()
        front = nil; window.resignKey(); pump(0.1)
        check("another window in front closes it", !gate.on)
        land(); front = window; window.becomeKey()

        lib.panel = .settings
        pump(1.2)
        guard let sheet = window.attachedSheet else { return check("the settings open", false) }
        front = sheet
        gate.open()
        pump(0.1)
        let panel = gate.panel
        check("over a sheet it covers the whole window", gate.place == .cover && panel?.frame == window.frame && panel?.parent === sheet, "\(String(describing: panel?.frame)) \(window.frame)")
        check("without a title bar, a frame or a shadow", panel?.styleMask == .borderless && panel?.hasShadow == false && panel?.canBecomeMain == false && panel?.canBecomeKey == true)
        land()
        if let page = panel?.contentView { write(picture(page), "\(out)/over-settings.png") }
        key("\u{1b}", 53); land()
        check("Escape closes only the panel", gate.place == nil && gate.panel == nil && lib.panel == .settings)
        check("and the sheet has the keyboard again", front === sheet)
        gate.open(); pump(0.1); land()
        key("", start)
        check("a deck key closes it over a sheet", !gate.on)
        land()
        gate.open(); pump(0.1); land()
        gate.panel?.performClose(nil)
        let item = NSMenuItem(title: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        check("Close in the menu works", !gate.on && gate.panel?.validateMenuItem(item) == true)
        land()
        lib.panel = nil
        pump(1)
        front = window

        window.orderOut(nil)
        home = nil
        gate.open()
        pump(0.1)
        guard let alone = gate.panel else { return check("without the main window it stands alone", false) }
        check("without the main window it stands alone", gate.place == .alone && alone.frame.size == NSSize(width: 480, height: 360) && !window.isVisible)
        var at = 0
        for ms in [0, 67, 133, 200, 250, 300, 400, 500] {
            gate.stage!.advance(Double(ms - at) / 1000)
            at = ms
            write(picture(alone.contentView!), "\(out)/alone-\(String(format: "%03d", ms)).png")
        }
        gate.open()
        check("once", gate.panel === alone)
        carried = 0
        mouse(.leftMouseDown, NSPoint(x: 100, y: 100), in: alone); mouse(.leftMouseDragged, NSPoint(x: 130, y: 100), in: alone); pump(0.1)
        check("it can be moved", carried == 1 && gate.on)
        click(NSPoint(x: 100, y: 100), in: alone); land()
        check("and a click closes it", gate.place == nil && gate.panel == nil && !window.isVisible)
        home = window
        window.orderFront(nil)
        front = window
        window.becomeKey()
        pump(0.3)
    }
    @MainActor static func live(_ lib: Library) {
        AboutStage.still = false
        swap(NSWindow.self, #selector(getter: NSWindow.occlusionState), #selector(NSWindow.benchHidden))
        gate.open(); pump(1)
        check("out of sight it is there at once", gate.on && gate.stage?.look.shown == 1)
        gate.leave(); pump(0.05)
        check("and gone at once", gate.place == nil)
        swap(NSWindow.self, #selector(getter: NSWindow.occlusionState), #selector(NSWindow.benchHidden))
        swap(NSWindow.self, #selector(getter: NSWindow.occlusionState), #selector(NSWindow.benchSeen))
        for round in 0..<4 {
            let wall = CACurrentMediaTime(), busy = cpu()
            gate.open()
            while CACurrentMediaTime() - wall < 3, (gate.stage?.look.dark ?? 0) == 0 { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001)); CATransaction.flush() }
            print("first frame", round, Int((CACurrentMediaTime() - wall) * 1000), "ms,", Int((cpu() - busy) / 1_000_000), "ms of work")
            pump(0.8)
            gate.leave()
            pump(0.8)
        }
        gate.open()
        let from = CACurrentMediaTime()
        var steps = Set<Double>()
        while CACurrentMediaTime() - from < 1.5, gate.stage?.look.note != 1 { pump(0.002); if let dark = gate.stage?.look.mark.x, dark > 0 { steps.insert(gate.stage!.look.dark + gate.stage!.look.shown + gate.stage!.look.note) } }
        let took = CACurrentMediaTime() - from
        print("live opening", Int(took * 1000), "ms,", steps.count, "different frames")
        check("it runs by itself", gate.stage?.look.note == 1 && took < 1, "\(took)")
        gate.leave()
        let back = CACurrentMediaTime()
        while CACurrentMediaTime() - back < 1.5, gate.place != nil { pump(0.002) }
        print("live closing", Int((CACurrentMediaTime() - back) * 1000), "ms")
        check("and back", gate.place == nil && gate.stage == nil)
        swap(NSWindow.self, #selector(getter: NSWindow.occlusionState), #selector(NSWindow.benchSeen))
    }
    @MainActor static func sizes(_ lib: Library) throws {
        let theme = window.contentView!.superview!
        let still = picture(theme)
        write(still, "\(out)/home.png")
        let over = NSEvent.mouseEvent(with: .mouseMoved, location: spot, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
        window.contentView!.mouseMoved(with: over)
        pump(0.3)
        shot("mark-hover")
        mouse(.leftMouseDown, spot); pump(0.2)
        shot("mark-pressed")
        mouse(.leftMouseDragged, NSPoint(x: spot.x + 12, y: spot.y)); mouse(.leftMouseUp, spot); pump(0.2)
        window.contentView!.mouseMoved(with: NSEvent.mouseEvent(with: .mouseMoved, location: NSPoint(x: 700, y: 300), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!)
        pump(0.2)
        gate.open()
        pump(0.1)
        let start = picture(theme)
        write(start, "\(out)/open-000.png")
        var worst = 0
        for y in 0..<120 { for x in 160..<270 {
            let a = still.colorAt(x: x, y: y)!, b = start.colorAt(x: x, y: y)!
            worst = max(worst, Int(abs(a.redComponent - b.redComponent) * 255))
        } }
        check("the mark takes off from the very same pixels", worst <= 12, "\(worst)")
        var at = 0
        for ms in [33, 67, 100, 133, 167, 200, 250, 300, 350, 400, 450, 500] {
            gate.stage!.advance(Double(ms - at) / 1000)
            at = ms
            shot("open-\(String(format: "%03d", ms))")
        }
        land()
        gate.leave()
        at = 0
        for ms in [33, 67, 100, 150, 200, 250, 300, 340] {
            gate.stage?.advance(Double(ms - at) / 1000)
            at = ms
            shot("shut-\(String(format: "%03d", ms))")
        }
        land()
        let after = picture(theme)
        var left = 0
        for y in stride(from: 0, to: 400, by: 3) { for x in stride(from: 0, to: 2900, by: 7) {
            left = max(left, Int(abs(still.colorAt(x: x, y: y)!.redComponent - after.colorAt(x: x, y: y)!.redComponent) * 255))
        } }
        check("the window looks as before", left <= 24, "\(left)")
        for (wide, high) in [(1120.0, 730.0), (1120, 560), (1728, 1117), (2560, 1440)] {
            window.contentMinSize = .zero
            window.setContentSize(NSSize(width: wide, height: high))
            pump(0.6)
            gate.open(); pump(0.1); land()
            if let stage = gate.stage { write(picture(stage), "\(out)/size-\(Int(stage.bounds.width))x\(Int(stage.bounds.height)).png") }
            gate.leave(); land()
        }
    }
}
