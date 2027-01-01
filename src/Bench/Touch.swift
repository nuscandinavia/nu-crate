import AppKit
import SwiftUI
import StudioKit

final class TouchWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

@main struct Touch {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        UserDefaults.standard.register(defaults: [WaveShape.key: WaveShape.full.rawValue])
        let lib = try Library()
        lib.setCount(2)
        struct Host: View {
            @ObservedObject var lib: Library
            var body: some View { DeckPanel(decks: lib.visible, active: $lib.active).studioFocusBoundary {} }
        }
        let size = NSSize(width: 1500, height: DeckPanel.height)
        let host = NSHostingView(rootView: Host(lib: lib))
        host.safeAreaRegions = []
        let window = TouchWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        func pump(_ t: Double = 0.12) {
            let end = Date().addingTimeInterval(t)
            while Date() < end {
                if let e = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { app.sendEvent(e) }
                host.layoutSubtreeIfNeeded()
                CATransaction.flush()
            }
        }
        app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true, with: "AXEnhancedUserInterface")
        pump(3)
        let d = lib.visible
        for deck in d { deck.seek(60) }
        pump()
        struct Item { let role: String, label: String, value: String, help: String, frame: NSRect }
        func tree() -> [Item] {
            var out = [Item]()
            func walk(_ e: NSObject, _ depth: Int) {
                guard depth < 60 else { return }
                func read(_ name: String) -> Any? { e.responds(to: NSSelectorFromString(name)) ? e.perform(NSSelectorFromString(name))?.takeUnretainedValue() : nil }
                let label = read("accessibilityLabel") as? String ?? "", role = read("accessibilityRole") as? String ?? ""
                let value = read("accessibilityValue").map { "\($0)" } ?? ""
                let frame = (e as? NSAccessibilityElementProtocol)?.accessibilityFrame() ?? (e.value(forKey: "accessibilityFrame") as? NSValue)?.rectValue ?? .zero
                if !label.isEmpty || !value.isEmpty { out.append(Item(role: role, label: label, value: value, help: read("accessibilityHelp") as? String ?? "", frame: frame)) }
                for child in read("accessibilityChildren") as? [NSObject] ?? [] { walk(child, depth + 1) }
            }
            walk(host, 0)
            return out
        }
        func find(_ label: String, _ deck: Int) -> NSPoint {
            let hits = tree().filter { $0.label == label && $0.frame.width > 0 }
            let mid = window.frame.midX
            guard let hit = hits.first(where: { deck == 1 ? $0.frame.midX < mid : $0.frame.midX > mid }) else { print("MISSING", label, deck); return .zero }
            return window.convertPoint(fromScreen: NSPoint(x: hit.frame.midX, y: hit.frame.midY))
        }
        var number = 0
        func send(_ type: NSEvent.EventType, _ p: NSPoint, _ count: Int = 1, _ flags: NSEvent.ModifierFlags = []) {
            number += 1
            app.postEvent(NSEvent.mouseEvent(with: type, location: p, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                             context: nil, eventNumber: number, clickCount: count, pressure: type == .leftMouseUp ? 0 : 1)!, atStart: false)
        }
        func click(_ p: NSPoint, _ times: Int = 1) {
            for n in 1...times { send(.leftMouseDown, p, n); send(.leftMouseUp, p, n); pump(0.05) }
            pump(0.1)
        }
        func drag(_ p: NSPoint, _ dy: CGFloat, _ steps: Int = 10, _ flags: NSEvent.ModifierFlags = []) {
            func direct(_ type: NSEvent.EventType, _ y: CGFloat) {
                number += 1
                window.sendEvent(NSEvent.mouseEvent(with: type, location: NSPoint(x: p.x, y: y), modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                                                    windowNumber: window.windowNumber, context: nil, eventNumber: number, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!)
            }
            direct(.leftMouseDown, p.y); pump(0.03)
            for i in 1...steps { direct(.leftMouseDragged, p.y - dy * CGFloat(i) / CGFloat(steps)); pump(0.02) }
            direct(.leftMouseUp, p.y - dy); pump(0.6)
        }
        if CommandLine.arguments.contains("tree") {
            for i in tree() { print(i.role.padding(toLength: 18, withPad: " ", startingAt: 0), "[\(i.label)] = [\(i.value)] help [\(i.help)] \(Int(i.frame.width))x\(Int(i.frame.height))") }
        }
        func check(_ name: String, _ ok: Bool) { print(ok ? "ok  " : "FAIL", name) }
        click(find("Deck 2", 2)); check("cover selects its deck", lib.active == 2 && lib.units[1].loaded)
        click(find("Loop", 1)); check("loop box starts a 16 beat loop, selects the deck", d[0].loopRange != nil && d[0].loopBeats == 16 && lib.active == 1)
        click(find("Halve loop", 1)); check("left arrow halves", d[0].loopBeats == 8 && d[0].loopRange != nil)
        click(find("Double loop", 1)); click(find("Double loop", 1)); check("right arrow doubles", d[0].loopBeats == 32)
        click(find("Loop", 1)); check("loop box stops", d[0].loopRange == nil && d[0].loopBeats == 32)
        for _ in 0..<4 { click(find("Double loop", 2)) }
        check("arrows alone never start a loop, limit 128", d[1].loopRange == nil && d[1].loopBeats == 128)
        for _ in 0..<9 { click(find("Halve loop", 2)) }
        check("limit 1", d[1].loopBeats == 1)
        d[0].loop(0.5); pump(); print("     half beat shows", tree().first { $0.label == "Loop" }?.value ?? "-"); d[0].toggleLoop(); d[0].resizeLoop(2)
        click(find("Quantize", 1)); check("Q off", !d[0].quantize); click(find("Quantize", 1)); check("Q on", d[0].quantize)
        click(find("Master tempo", 1)); check("MT off", !d[0].keyLock); click(find("Master tempo", 1)); check("MT on", d[0].keyLock)
        click(find("Master", 2)); check("master moves to deck 2", d[1].isMaster && !d[0].isMaster); click(find("Master", 1))
        d[0].updateInfo(key: "8A", genre: ""); d[1].updateInfo(key: "3B", genre: ""); pump()
        click(find("Slip", 1)); check("the small Slip turns slip on", d[0].silent.on && !d[1].silent.on && lib.active == 1); click(find("Slip", 1)); check("and off", !d[0].silent.on)
        check("only the deck behind the master has a key light", tree().filter { $0.label == "Key sync" && $0.frame.width > 0 }.count == 1 && d[1].keyFit == .apart)
        click(find("Key sync", 2)); check("the light locks the key", d[1].keySynced && d[1].keyFit == .locked && d[1].keyShift != 0 && !d[1].showGrid && lib.active == 2)
        click(find("Key sync", 2)); check("and lets go", !d[1].keySynced && d[1].keyFit == .fits); d[1].setKey(semitones: 0); pump()
        for (deck, item) in [(1, "Slip"), (2, "Key sync")] { if let at = tree().first(where: { $0.label == item && ($0.frame.midX < window.frame.midX) == (deck == 1) }) { print("    ", item, Int(at.frame.width), "x", Int(at.frame.height)) } }
        let slider = find("Deck 1 tempo", 1), other = find("Deck 2 tempo", 2)
        click(slider); check("a click on the slider changes nothing", d[0].rate == 1)
        click(NSPoint(x: slider.x, y: slider.y - 80)); check("a click on the track does not jump", d[0].rate == 1)
        drag(slider, 53); print("     53 pt down:", d[0].rate); check("down is faster, relative", d[0].rate > 1.03 && d[0].rate < 1.06)
        drag(slider, -300); print("     300 pt up:", d[0].rate); check("stops at the last whole BPM inside -10%", { let low = d[0].bpm * 0.9, now = d[0].bpm * d[0].rate; return abs(now - now.rounded()) < 1e-6 && now >= low - 1e-6 && now < low + 1 }())
        click(slider, 2); check("double click resets", d[0].rate == 1)
        drag(slider, 53, 10, .shift); print("     53 pt down with Shift:", d[0].rate); check("Shift is ten times finer", d[0].rate > 1.003 && d[0].rate < 1.006)
        drag(slider, -4.2); print("     back near zero:", d[0].rate); check("detent holds zero", d[0].rate == 1)
        UserDefaults.standard.setVolatileDomain(["studio.tempoRange": 50], forName: UserDefaults.argumentDomain); pump()
        check("deck 2 follows by itself", d[1].synced)
        let before = (d[0].rate, d[1].rate)
        drag(other, 60); check("a follower's slider moves both and keeps the link", d[1].rate > before.1 && abs(d[0].rate / before.0 - d[1].rate / before.1) < 1e-9 && d[1].synced && d[0].isMaster)
        print("     follower:", tree().first { $0.label == "Deck 2 tempo" }.map { $0.value + " | " + $0.help } ?? "-")
        click(other, 2); check("a double click resets both", d[1].rate == before.1 && d[0].rate == before.0)
        click(find("Sync", 2)); check("sync releases", !d[1].synced && !d[1].syncOn)
        click(find("Sync", 2)); check("sync links again", d[1].synced && d[1].syncOn); click(find("Sync", 2))
        check("nothing took the keyboard", !(window.firstResponder is NSTextView))
        click(find("Memory cues", 1)); pump(0.3); check("countdown opens the memory panel", d[0].showMemory); d[0].showMemory = false; pump(0.4)
        click(find("Tempo and key", 1)); pump(0.3); check("BPM opens the beatgrid panel", d[0].showGrid); d[0].showGrid = false; pump(0.4)
        let beat = find("Tempo and key", 1); click(NSPoint(x: beat.x + 20, y: beat.y - 22)); pump(0.3); check("the key line opens it too", d[0].showGrid && !d[0].keySynced); d[0].showGrid = false; pump(0.4)
        let memories = d[0].memory.count, hot = d[0].hot
        check("no cue was edited", memories == d[0].memory.count && hot == d[0].hot && !d[0].canUndo)
        exit(0)
    }
}
