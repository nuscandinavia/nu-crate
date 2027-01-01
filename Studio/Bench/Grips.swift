import AppKit
import SwiftUI
import StudioKit

final class GripWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}
final class GripHost<T: View>: NSHostingView<T> { override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true } }
nonisolated(unsafe) var lifts: [(text: String, frame: NSRect, at: NSPoint)] = []
extension NSView {
    @objc func gripDrag(with items: [NSDraggingItem], event: NSEvent, source: NSDraggingSource) -> NSDraggingSession? {
        lifts.append((items[0].item as? String ?? "", items[0].draggingFrame, convert(event.locationInWindow, from: nil)))
        return nil
    }
}

@main struct Grips {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        method_exchangeImplementations(class_getInstanceMethod(NSView.self, #selector(NSView.beginDraggingSession(with:event:source:)))!,
                                       class_getInstanceMethod(NSView.self, #selector(NSView.gripDrag(with:event:source:)))!)
        let lib = try Library()
        var ejected = [Int](), failures = 0
        func check(_ name: String, _ good: Bool, _ note: Any = "") { if !good { failures += 1 }; print(good ? "ok  " : "FAIL", name, note) }
        for count in [2, 4] {
            lib.setCount(count)
            let decks = lib.visible, deck = decks[0]
            let size = NSSize(width: 1500, height: DeckSizes(count, .full).height)
            var active = 1
            let host = GripHost(rootView: DeckPanel(decks: decks, active: Binding(get: { active }, set: { active = $0 }), onEject: { ejected.append($0) })
                .environment(\.trackMenu, lib).preferredColorScheme(.dark))
            host.safeAreaRegions = []
            let window = GripWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            window.setContentSize(size)
            window.alphaValue = 0
            window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
            window.orderBack(nil)
            _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
            func pump(_ t: Double) {
                let end = Date().addingTimeInterval(t)
                while Date() < end {
                    if let e = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.002), inMode: .default, dequeue: true) { app.sendEvent(e) }
                    host.layoutSubtreeIfNeeded(); CATransaction.flush()
                }
            }
            var number = 0
            func send(_ type: NSEvent.EventType, _ p: CGPoint) {
                if type == .leftMouseDown { number += 1 }
                app.postEvent(NSEvent.mouseEvent(with: type, location: NSPoint(x: p.x, y: size.height - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: window.windowNumber, context: nil, eventNumber: number, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!, atStart: false)
                pump(0.006)
            }
            func state() -> [Bool] { [deck.silent.on, deck.syncOn, deck.isMaster, deck.quantize, deck.keyLock, deck.showGrid, deck.showMemory] }
            let end = Date().addingTimeInterval(12)
            while !deck.waveReady && deck.error == nil && Date() < end { pump(0.1) }
            check("\(count) decks: loaded", deck.loaded, deck.title)
            let lanes = CGFloat(count) * (DeckSizes(count, .full).lane + 1)
            func frame(_ label: String) -> CGRect? {
                func walk(_ e: Any, _ depth: Int) -> CGRect? {
                    guard depth < 80, let o = e as? NSObject else { return nil }
                    func ask(_ name: String) -> Any? { o.responds(to: NSSelectorFromString(name)) ? o.perform(NSSelectorFromString(name))?.takeUnretainedValue() : nil }
                    if ["accessibilityLabel", "accessibilityTitle"].contains(where: { ask($0) as? String == label }), let r = (o as? NSAccessibilityElementProtocol)?.accessibilityFrame(), r.width > 0 { return window.convertFromScreen(r) }
                    for c in ask("accessibilityChildren") as? [Any] ?? [] { if let hit = walk(c, depth + 1) { return hit } }
                    return nil
                }
                return walk(host, 0).map { CGRect(x: $0.minX, y: size.height - $0.maxY, width: $0.width, height: $0.height) }
            }
            let patience = Date().addingTimeInterval(8)
            while frame("Eject deck 1") == nil && Date() < patience { pump(0.2) }
            guard let cover = frame("Eject deck 1") else { check("cover found", false); continue }
            let columnEnd = (size.width - 250) / 2
            pump(0.6)
            send(.leftMouseDown, CGPoint(x: cover.maxX + 30, y: cover.minY + 10)); send(.leftMouseUp, CGPoint(x: cover.maxX + 30, y: cover.minY + 10)); pump(0.3)
            check("\(count) decks: header place", cover.minY > lanes, cover)
            var map = [String]()
            for y in [cover.minY + 6, cover.midY, cover.maxY - 6] {
                var line = "", x = cover.minX + 3
                while x < columnEnd - 8 {
                    lifts = []
                    let before = state(), out = ejected.count
                    send(.leftMouseDown, CGPoint(x: x, y: y))
                    for n in 1...6 { send(.leftMouseDragged, CGPoint(x: x + CGFloat(n), y: y + CGFloat(n))) }
                    send(.leftMouseUp, CGPoint(x: x + 6, y: y + 6))
                    let changed = state() != before || ejected.count != out
                    if let lift = lifts.first {
                        if lift.text != DeckDropTarget.prefix + deck.id || !lift.frame.contains(lift.at) { check("payload and card at \(x)", false, lift) }
                    }
                    line += lifts.count == 1 ? changed ? "!" : "D" : lifts.isEmpty ? changed ? "b" : "." : "2"
                    if changed {
                        if deck.showGrid { deck.showGrid = false }; if deck.showMemory { deck.showMemory = false }
                        if deck.silent.on != before[0] { deck.toggleSlip() }
                        pump(0.3)
                    }
                    x += 8
                }
                map.append(line)
            }
            print(map.joined(separator: "\n"))
            check("\(count) decks: the cover drags", map.allSatisfy { $0.hasPrefix("DDDD") })
            check("\(count) decks: nothing pressed by a drag", map.allSatisfy { !$0.contains("!") && !$0.contains("2") })
            let share = Double(map.joined().filter { $0 == "D" }.count) / Double(map.joined().count)
            check("\(count) decks: share of the top that drags", share > (count == 2 ? 0.85 : 0.55), String(format: "%.0f %%", share * 100))
            ejected = []
            send(.leftMouseDown, CGPoint(x: cover.midX, y: cover.midY)); send(.leftMouseUp, CGPoint(x: cover.midX, y: cover.midY)); pump(0.2)
            check("\(count) decks: a click on the cover still ejects", ejected == [1], ejected)
            active = 2
            lifts = []
            send(.leftMouseDown, CGPoint(x: cover.maxX + 30, y: cover.minY + 10)); send(.leftMouseUp, CGPoint(x: cover.maxX + 30, y: cover.minY + 10)); pump(0.4)
            check("\(count) decks: a click on the title selects the deck", active == 1 && lifts.isEmpty, active)
            check("\(count) decks: back on its own deck is nothing", DeckGrip.returns(deck.id, to: 1) && !DeckGrip.returns(deck.id, to: 2) && !DeckGrip.returns("1", to: 1))
            if let tempo = frame("Tempo and key") {
                send(.leftMouseDown, CGPoint(x: tempo.midX, y: tempo.midY)); send(.leftMouseUp, CGPoint(x: tempo.midX, y: tempo.midY)); pump(0.3)
                check("\(count) decks: a click on the tempo opens its panel", deck.showGrid)
                deck.showGrid = false; pump(0.3)
            } else { check("tempo found", false) }
            window.orderOut(nil)
        }
        print(failures == 0 ? "ALL OK" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }
}
