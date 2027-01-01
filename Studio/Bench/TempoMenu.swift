import AppKit
import SwiftUI
import StudioKit

@main struct TempoMenu {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let saved = UserDefaults.standard
        saved.removeObject(forKey: PitchEngine.key)
        saved.removeObject(forKey: Deck.tempoRangeKey)
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        let fixture = try Fixture(2)
        defer { try? FileManager.default.removeItem(at: fixture.folder) }
        let lib = try fixture.library()
        lib.setCount(2)
        lib.load("1000", to: 1)
        lib.load("1001", to: 2)
        let deck = lib.visible[0], fader = TempoFader(frame: NSRect(x: 0, y: 0, width: 24, height: 200))
        let window = NSWindow(contentRect: fader.frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = fader
        var opened = 0, moved = 0, failed = 0
        func check(_ name: String, _ ok: Bool) { print(ok ? "ok  " : "FAIL", name); failed += ok ? 0 : 1 }
        func event(_ kind: NSEvent.EventType, _ y: Double, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
            NSEvent.mouseEvent(with: kind, location: NSPoint(x: 12, y: y), modifierFlags: flags, timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        for live in [true, false] {
            (opened, moved) = (0, 0)
            fader.show(TempoTrack(shift: 0, range: 0.1, live: live) { _ in moved += 1 } reset: { moved += 1 } activate: {} menu: { opened += 1 })
            fader.rightMouseDown(with: event(.rightMouseDown, 60))
            check("a right click opens it, \(live ? "free" : "linked")", opened == 1)
            fader.mouseDown(with: event(.leftMouseDown, 60, .control))
            fader.mouseDragged(with: event(.leftMouseDragged, 120, .control))
            fader.mouseUp(with: event(.leftMouseUp, 120, .control))
            check("so does a control click, and the tempo stays", opened == 2 && moved == 0)
        }
        fader.show(TempoTrack(shift: 0, range: 0.1, live: true) { _ in moved += 1 } reset: {} activate: {} menu: { opened += 1 })
        fader.mouseDown(with: event(.leftMouseDown, 60))
        fader.rightMouseDown(with: event(.rightMouseDown, 60))
        fader.mouseDragged(with: event(.leftMouseDragged, 120))
        fader.mouseUp(with: event(.leftMouseUp, 120))
        check("a drag still works and is not interrupted", moved == 1 && opened == 2)
        var shift = 0.0, range = 0.1, calls = 0
        func sync() {
            fader.show(TempoTrack(shift: shift, range: range, live: true) { shift = $0; calls += 1; sync() } reset: { shift = 0; sync() } activate: {} menu: { opened += 1 })
        }
        func drag(_ steps: [Double], _ flags: NSEvent.ModifierFlags = []) {
            fader.mouseDown(with: event(.leftMouseDown, 100, flags))
            for y in steps { fader.mouseDragged(with: event(.leftMouseDragged, 100 + y, flags)) }
            fader.mouseUp(with: event(.leftMouseUp, 100 + (steps.last ?? 0), flags))
        }
        for (side, away) in [(1.0, -40.0), (-1, 40)] {
            let name = side > 0 ? "faster" : "slower"
            (shift, range, calls) = (0.2387654 * side, 0.5, 0)
            sync()
            for next in [0.16, 0.1, 0.06] { range = next; sync() }
            check("changing the range sets no tempo, \(name)", calls == 0 && shift == 0.2387654 * side)
            drag([]); drag([0])
            check("nor does a click on the resting knob, \(name)", calls == 0)
            drag([away, away * 3])
            check("pulling further out does nothing, \(name)", calls == 0 && shift == 0.2387654 * side)
            drag([away > 0 ? -1 : 1])
            print("     first point inwards:", shift)
            check("the first move does not jump, \(name)", calls == 1 && abs(abs(shift) - 0.2387654) < 0.0011 && abs(shift) < 0.2387654)
            let before = shift
            drag([away > 0 ? -10 : 10], .shift)
            print("     ten fine points inwards:", shift - before)
            check("Shift is fine out there too, \(name)", abs(shift - before) > 0.0005 && abs(shift - before) < 0.0009)
            drag([-away * 100])
            check("a long pull ends at the far end, \(name)", abs(shift + 0.06 * side) < 1e-9)
            drag([away * 100])
            check("back inside it stays inside, \(name)", abs(shift - 0.06 * side) < 1e-9)
        }
        shift = 0.24; sync()
        fader.mouseDown(with: NSEvent.mouseEvent(with: .leftMouseDown, location: NSPoint(x: 12, y: 100), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 2, pressure: 1)!)
        fader.mouseUp(with: event(.leftMouseUp, 100))
        check("a double click resets from outside the range", shift == 0)
        func whole(_ bpm: Double, _ start: Double, _ steps: [(Double, NSEvent.ModifierFlags)], range: Double = 0.1) -> [Double] {
            var now = start / bpm - 1, seen: [Double] = []
            func sync() {
                fader.show(TempoTrack(shift: now, range: range, live: true, bpm: bpm) { now = $0; seen.append(bpm * (1 + now)); sync() } reset: { now = 0; sync() } activate: {} menu: {})
            }
            sync()
            fader.mouseDown(with: event(.leftMouseDown, 100))
            for (y, flags) in steps { fader.mouseDragged(with: event(.leftMouseDragged, 100 + y, flags)) }
            fader.mouseUp(with: event(.leftMouseUp, 100))
            return seen
        }
        let up = whole(128, 128, (1...83).map { (-Double($0), []) })
        print("     a slow pull at 128:", up)
        check("the slider stops at every whole BPM", up.map { ($0 * 1e6).rounded() / 1e6 } == (129...140).map(Double.init))
        check("and holds the last one inside the range", abs((up.last ?? 0) - 140) < 1e-9)
        let odd = whole(127.96, 127.96, (1...40).map { (-Double($0), []) })
        check("a track at 127.96 lands on whole numbers too", odd.allSatisfy { abs($0 - $0.rounded()) < 1e-9 } && !odd.isEmpty)
        let fine = whole(128, 128, [(-10, []), (-10, .shift), (-14, .shift), (-20, .shift)])
        print("     with Shift:", fine)
        check("Shift moves freely from there", fine.count > 1 && fine[0] > fine[0].rounded() - 1e-9 && fine.last! > fine[0] && fine.last! < fine[0] + 0.5)
        fader.show(TempoTrack(shift: 0, range: 0.1, live: true, bpm: 128) { _ in } reset: {} activate: {} menu: {})
        func stamp() -> [String] { (fader.layer?.sublayers ?? []).compactMap { $0 as? CATextLayer }.filter { !$0.isHidden }.compactMap { $0.string as? String } }
        fader.mouseDown(with: event(.leftMouseDown, 100))
        fader.mouseDragged(with: event(.leftMouseDragged, 93))
        check("the knob shows the BPM while it moves", stamp().contains("129"))
        fader.mouseUp(with: event(.leftMouseUp, 93))
        check("and only while it moves", !stamp().contains("129"))
        do {
            let bpm = deck.bpm
            deck.setTempo(1)
            deck.stepTempo(up: false)
            let low = bpm * deck.rate
            check("the tempo key goes to the next whole BPM", abs(low - low.rounded()) < 1e-6 && low < bpm && low > bpm - 1.26)
            saved.set(false, forKey: Deck.tempoSnapKey)
            deck.setTempo(1); deck.stepTempo(up: false)
            check("with snap off it is 1%", abs(deck.rate - 0.99) < 1e-9)
            saved.removeObject(forKey: Deck.tempoSnapKey)
            deck.setTempo(1)
        }
        for (name, view) in [("tempo", AnyView(TempoPanel(deck: deck))), ("grid", AnyView(GridPanel(deck: deck)))] {
            let panel = Stand(view.preferredColorScheme(.dark), NSHostingView(rootView: view).fittingSize)
            for engine in [PitchEngine.two, .one] {
                panel.press("Pitch engine NU PITCH \(engine.rawValue)")
                check("\(name) panel saves NU PITCH \(engine.rawValue)", PitchEngine.saved == engine)
            }
            panel.press("Increase speed")
            check("\(name) panel changes the speed", abs(deck.rate - 1.001) < 1e-9)
            panel.press("Reset")
            check("\(name) panel resets it", deck.rate == 1)
            deck.setTempo(1.24)
            for percent in [6, 10, 16, 50] {
                panel.press("Tempo range for all decks ±\(percent)%")
                check("\(name) panel saves ±\(percent)%, the tempo stays", saved.integer(forKey: Deck.tempoRangeKey) == percent && deck.rate == 1.24)
            }
            saved.set(33, forKey: Deck.tempoRangeKey)
            check("an unknown range counts as the standard", Deck.tempoRange(saved.integer(forKey: Deck.tempoRangeKey)) == 10)
            check("\(name) panel starts with snap on", Deck.tempoSnaps)
            panel.press("Tempo snap")
            check("\(name) panel turns it off", !Deck.tempoSnaps)
            panel.press("Tempo snap")
            check("\(name) panel turns it on again", Deck.tempoSnaps)
            saved.removeObject(forKey: Deck.tempoSnapKey)
            deck.setTempo(1)
            saved.removeObject(forKey: Deck.tempoRangeKey)
            failed += panel.failed
        }
        struct Host: View {
            @ObservedObject var lib: Library
            var body: some View { DeckPanel(decks: lib.visible, active: $lib.active).preferredColorScheme(.dark) }
        }
        let other = lib.visible[1]
        let decks = Stand(Host(lib: lib), NSSize(width: 1120, height: DeckPanel.height))
        decks.pump(2)
        func faders() -> [TempoFader] {
            func walk(_ v: NSView) -> [TempoFader] { (v as? TempoFader).map { [$0] } ?? v.subviews.flatMap(walk) }
            return walk(decks.rig.root)
        }
        func ends() -> [[String]] { faders().map { ($0.layer?.sublayers ?? []).compactMap { $0 as? CATextLayer }.filter { !$0.isHidden }.compactMap { $0.string as? String } } }
        func limits(_ n: Int) -> [Double] {
            guard let hit = decks.find("Deck \(n) tempo") else { return [] }
            return ["accessibilityMinValue", "accessibilityMaxValue"].compactMap { (hit.perform(NSSelectorFromString($0))?.takeUnretainedValue() as? NSNumber)?.doubleValue }
        }
        func spoken(_ n: Int) -> Double {
            (decks.find("Deck \(n) tempo")?.perform(NSSelectorFromString("accessibilityValue"))?.takeUnretainedValue() as? NSNumber)?.doubleValue ?? .nan
        }
        if other.synced { other.toggleSync() }
        if deck.synced { deck.toggleSync() }
        deck.setTempo(1.24)
        other.setTempo(0.97)
        let picker = Stand(TempoPanel(deck: deck).preferredColorScheme(.dark), NSHostingView(rootView: TempoPanel(deck: deck)).fittingSize)
        for percent in [16, 50, 6, 10] {
            picker.press("Tempo range for all decks ±\(percent)%")
            decks.pump(0.3)
            check("both sliders show ±\(percent)", ends() == [["−\(percent)", "+\(percent)"], ["−\(percent)", "+\(percent)"]])
            check("both tempos stay at ±\(percent)", deck.rate == 1.24 && other.rate == 0.97)
            print("     accessible limits:", limits(1), limits(2), spoken(1), spoken(2))
            check("the true value reaches accessibility at ±\(percent)", abs(spoken(1) - 24) < 1e-6 && abs(spoken(2) + 3) < 1e-6)
            if let out = words.last { decks.shot(out, "decks-\(percent)") }
        }
        other.sync(to: deck)
        decks.pump(0.4)
        let ratio = other.bpm * other.rate / (deck.bpm * deck.rate)
        print("     follower rate:", other.rate, "ratio", ratio)
        check("sync still reaches past the range", other.synced && [0.5, 1, 2].contains { abs($0 - ratio) < 1e-6 } && abs(other.rate - 1) > 0.1)
        if let out = words.last { decks.shot(out, "decks-linked") }
        let kept = deck.bpm * deck.rate / (other.bpm * other.rate)
        for (name, moved, still) in [("follower", other, deck), ("master", deck, other)] {
            let before = still.rate
            moved.setTempo(moved.rate * 1.01)
            check("moving the \(name) moves both", other.synced && deck.isMaster && abs(still.rate / before - 1.01) < 1e-9 && abs(deck.bpm * deck.rate / (other.bpm * other.rate) - kept) < 1e-9)
        }
        let grip = faders()[1], place = grip.convert(NSPoint(x: 12, y: 100), to: nil)
        func pull(_ type: NSEvent.EventType, _ y: Double) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: NSPoint(x: place.x, y: place.y + y), modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        let start = (deck.rate, other.rate)
        grip.mouseDown(with: pull(.leftMouseDown, 0))
        grip.mouseDragged(with: pull(.leftMouseDragged, other.rate > 1 ? 12 : -12))
        if let out = words.last { decks.pump(0.3); decks.shot(out, "decks-drag") }
        grip.mouseUp(with: pull(.leftMouseUp, 0))
        check("dragging the follower's slider moves the master too", other.rate != start.1 && abs(deck.rate / start.0 - other.rate / start.1) < 1e-9)
        let landed = other.bpm * other.rate
        print("     the follower landed on", landed)
        check("and it lands on a whole BPM", abs(landed - landed.rounded()) < 1e-6)
        saved.set(false, forKey: Deck.tempoSnapKey)
        decks.pump(0.3)
        grip.mouseDown(with: pull(.leftMouseDown, 0))
        grip.mouseDragged(with: pull(.leftMouseDragged, other.rate > 1 ? 5 : -5))
        grip.mouseUp(with: pull(.leftMouseUp, 0))
        let loose = other.bpm * other.rate
        print("     with snap off", loose)
        check("with snap off it stops in between", abs(loose - loose.rounded()) > 1e-3)
        saved.removeObject(forKey: Deck.tempoSnapKey)
        decks.pump(0.3)
        let held = other.rate
        picker.press("Tempo range for all decks ±6%")
        check("a linked deck keeps its link and tempo on a new range", other.synced && other.rate == held)
        failed += decks.failed + picker.failed
        saved.removeObject(forKey: Deck.tempoRangeKey)
        saved.removeObject(forKey: PitchEngine.key)
        print(failed == 0 ? "PASS" : "FAILED \(failed)")
        exit(failed == 0 ? 0 : 1)
    }
}
