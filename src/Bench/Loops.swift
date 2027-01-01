import AppKit
import SwiftUI
import StudioKit

final class LoopWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

extension NSApplication {
    nonisolated(unsafe) static var bench: NSWindow?
    @objc func benchMain() -> NSWindow? { Self.bench }
}

@main struct Loops {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let lib = try Library()
        lib.setCount(2)
        struct Host: View {
            @ObservedObject var lib: Library
            var body: some View { DeckPanel(decks: lib.visible, active: $lib.active).studioFocusBoundary {} }
        }
        let size = NSSize(width: Double(CommandLine.arguments.last ?? "") ?? 1500, height: DeckPanel.height)
        let host = NSHostingView(rootView: Host(lib: lib))
        host.safeAreaRegions = []
        let window = LoopWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        NSApplication.bench = window
        method_exchangeImplementations(class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.mainWindow))!, class_getInstanceMethod(NSApplication.self, #selector(NSApplication.benchMain))!)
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
        var failures = 0
        func check(_ name: String, _ ok: Bool, _ detail: String = "") { if !ok { failures += 1 }; print(ok ? "ok  " : "FAIL", name, detail) }
        let keys = SplitKeys()
        func key(_ code: UInt16, _ text: String, _ flags: NSEvent.ModifierFlags = []) -> Bool {
            var hit = false
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                             context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)!
                let took = keys.handle(event, lib)
                if type == .keyDown { hit = took }
            }
            pump(0.1)
            return hit
        }
        func state(_ x: Deck) -> String { "loop \(x.loopRange.map { "\($0.lowerBound)..\($0.upperBound)" } ?? "none") at \(x.position) playing \(x.playing) synced \(x.synced) master \(x.isMaster) error \(x.error ?? "-")" }
        func inside(_ x: Deck) -> Bool {
            guard let range = x.loopRange else { return false }
            pump(2.5)
            for _ in 0..<10 {
                pump(0.06)
                if x.position < range.lowerBound - 0.01 || x.position > range.upperBound + 0.02 { return false }
            }
            return x.loopRange == range
        }
        let waysOf: [[(String, () -> Bool)]] = [
            [("button", { click(find("Loop", 1)); return true }), ("t", { key(17, "t") }), ("shift e", { key(14, "E", .shift) }), ("command 2", { key(19, "2", .command) })],
            [("button", { click(find("Loop", 2)); return true }), ("y", { key(16, "y") }), ("shift u", { key(32, "U", .shift) }), ("command 7", { key(26, "7", .command) })]]
        for lead in 0...1 {
            for (name, sync, play) in [("follows and plays", true, true), ("sync off, plays", false, true), ("follows, paused", true, false)] {
                for x in d { if x.playing { x.playPause() }; if x.loopRange != nil { x.toggleLoop() } }
                let leader = d[lead], other = d[1 - lead]
                for x in d { x.seek(60) }
                if !leader.isMaster { leader.setMaster() }
                if other.syncOn != sync { other.toggleSync() }
                pump(0.2)
                leader.playPause(); pump(0.4)
                if play { other.playPause(); pump(0.4) }
                check("deck \(other.number) is not master, \(name)", leader.isMaster && !other.isMaster && other.playing == play && other.synced == sync, state(other))
                for (way, press) in waysOf[1 - lead] {
                    while other.loopBeats > 1 { other.resizeLoop(0.5) }
                    let before = leader.loopRange, took = press()
                    let on = other.loopRange != nil, held = play ? inside(other) : on
                    check("  \(way) starts a loop", took && on && held && leader.loopRange == before && leader.isMaster && leader.playing, state(other))
                    if other.loopRange != nil { _ = press(); check("  \(way) stops it", other.loopRange == nil) }
                }
            }
        }
        for side in 0...1 {
            for x in d { if x.playing { x.playPause() }; if x.loopRange != nil { x.toggleLoop() }; x.seek(60) }
            let leader = d[side], other = d[1 - side], number = other.number
            if !leader.isMaster { leader.setMaster() }
            if !other.syncOn { other.toggleSync() }
            pump(0.2)
            leader.playPause(); pump(0.4)
            other.playPause(); pump(0.4)
            while other.loopBeats > 2 { other.resizeLoop(0.5) }
            while other.loopBeats < 2 { other.resizeLoop(2) }
            other.clear("H")
            pump(0.1)
            click(find("Loop", number)); pump(0.2)
            let range = other.loopRange, others = other.hot, memory = other.memory
            click(find("Hot cue H", number)); pump(0.1)
            let said = tree().first { $0.label == "Hot cue H" && ($0.frame.midX < window.frame.midX) == (number == 1) }?.value ?? ""
            check("deck \(number) saves the running loop on an empty pad", range != nil && other.loopRange == range && other.loops.hot["H"]?.beats == 2 && other.hot["H"] == range?.lowerBound, state(other))
            check("  no other cue moves", other.hot.filter { $0.key != "H" } == others.filter { $0.key != "H" } && other.memory == memory)
            check("  its pad says so", said.contains("loop, 2 beats, on"), said)
            let back = number == 1 ? { key(17, "t") } : { key(16, "y") }
            _ = back()
            check("  the key leaves it", other.loopRange == nil)
            _ = back(); pump(0.8)
            check("  and goes back to it", other.loopRange == range && inside(other) && other.synced, state(other))
            _ = back()
            other.jump(32); pump(0.8)
            click(find("Hot cue H", number)); pump(1.2)
            check("  the pad jumps back and loops", other.loopRange == range && inside(other) && other.synced, state(other) + " " + other.syncState.summary)
        }
        print(failures == 0 ? "PASS" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }
}
