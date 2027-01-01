import AppKit
import SwiftUI
import StudioKit

@main struct Readouts {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let lib = try Library()
        struct Host: View {
            @ObservedObject var lib: Library
            var body: some View { DeckPanel(decks: lib.visible, active: $lib.active) }
        }
        let rig = Rig(Host(lib: lib), NSSize(width: 1500, height: DeckPanel.height))
        lib.setCount(4)
        rig.settle(20)
        while !lib.visible.allSatisfy({ $0.waveReady || $0.error != nil }) { rig.settle(20) }
        var failed = 0
        func check(_ name: String, _ ok: Bool) { print(ok ? "ok  " : "FAIL", name); failed += ok ? 0 : 1 }
        func all<V: NSView>(_ kind: V.Type) -> [V] {
            var out = [V]()
            func walk(_ view: NSView) { if let hit = view as? V { out.append(hit) }; view.subviews.forEach(walk) }
            walk(rig.root)
            return out
        }
        func time(_ deck: Deck, _ elapsed: Bool) -> String {
            let spent = Int(deck.position * 10), tenths = elapsed ? spent : max(0, Int(deck.duration * 10) - spent)
            return (elapsed ? "" : "−") + String(format: "%d:%02d.%d", tenths / 600, tenths / 10 % 60, tenths % 10)
        }
        func count(_ deck: Deck) -> String { deck.clock.countdown.map { "\($0.bars) · \($0.remainder)" } ?? "—" }
        func right(_ elapsed: Bool = false) -> Bool {
            let shown = all(ReadoutView.self).map(\.text).sorted()
            return shown == lib.visible.flatMap { [time($0, elapsed), count($0)] }.sorted()
        }
        func whole() -> Bool {
            all(ReadoutView.self).allSatisfy { view in
                let size: [CGFloat] = lib.visible.count == 4 ? [12, 11.5] : [13, 12.5]
                let wide = NSAttributedString(string: view.text, attributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: size[view.text.contains(":") ? 0 : 1], weight: .medium)]).size().width
                return view.frame.width >= wide - 0.5
            }
        }
        for number in [2, 4] {
            lib.setCount(number)
            rig.settle(30)
            check("\(number) decks: each shows its time and countdown", right() && all(ReadoutView.self).count == number * 2)
            var good = true, fits = true
            for n in 0..<120 {
                for deck in lib.visible { deck.seek(deck.duration * Double((n * 37 + deck.number * 11) % 120) / 120) }
                good = good && right()
                rig.settle(2)
                good = good && right()
                fits = fits && whole()
            }
            check("\(number) decks: right after every jump", good)
            check("\(number) decks: never cut off", fits)
            good = true
            for deck in lib.visible { deck.seek(55) }
            for n in 0..<2400 {
                for deck in lib.visible { deck.clock.time = 55 + Double(n) / 120 }
                good = good && right()
            }
            check("\(number) decks: right on every frame", good)
            let one = lib.visible[0], id = one.id
            one.eject()
            rig.settle(20)
            lib.load(id, to: one.number)
            while !one.waveReady && one.error == nil { rig.settle(20) }
            check("\(number) decks: right after a new load", right() && whole())
            func tiles(_ label: String) -> [Spoken.Tile] { all(Spoken.Tile.self).filter { $0.accessibilityLabel() == label } }
            check("\(number) decks: spoken names", tiles("Remaining time").count == number && tiles("Memory cues").count == number)
            check("\(number) decks: spoken cue", tiles("Memory cues").compactMap { $0.accessibilityValue() as? String }.sorted() == lib.visible.map { deck in
                deck.clock.countdown.map { "\($0.bars) bars and \($0.remainder) beats to the cue at \(StudioInk.stamp($0.at))" } ?? "No cue ahead"
            }.sorted())
            for tile in tiles("Remaining time") { _ = tile.accessibilityPerformPress() }
            rig.settle(20)
            check("\(number) decks: a press shows elapsed time", right(true) && tiles("Elapsed time").count == number)
            for tile in tiles("Elapsed time") { _ = tile.accessibilityPerformPress() }
            rig.settle(20)
            check("\(number) decks: and back", right())
        }
        lib.setCount(2)
        rig.settle(20)
        let deck = lib.visible[0]
        deck.seek(60)
        deck.playPause()
        func moves(_ seconds: Double, _ each: () -> Void = {}) -> Int {
            var last = deck.position, seen = 0
            let end = Date().addingTimeInterval(seconds)
            while Date() < end {
                each()
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.002))
                if deck.position != last { seen += 1; last = deck.position }
            }
            return seen
        }
        _ = moves(1)
        let shown = moves(1)
        StudioFrames.shared.watched = false
        let hidden = moves(1)
        deck.drag(by: 0.05)
        _ = moves(0.2)
        let dragged = moves(1) { deck.drag(by: 0.001) }
        deck.drop()
        _ = moves(1)
        let after = moves(1)
        StudioFrames.shared.watched = true
        let back = moves(1)
        print("     clock moves a second: shown \(shown), hidden \(hidden), dragged \(dragged), let go \(after), shown again \(back)")
        check("a hidden window follows the clock ten times a second", (5...12).contains(hidden) && (5...12).contains(after))
        check("a drag and a shown window run at full speed", shown > 40 && dragged > 40 && back > 40)
        deck.pause()
        check("paused, right", right())
        print(failed == 0 ? "PASS" : "FAILED \(failed)")
        exit(failed == 0 ? 0 : 1)
    }
}
