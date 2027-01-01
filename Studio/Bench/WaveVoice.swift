import AppKit
import StudioKit
import SwiftUI

@main struct WaveVoice {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let f = try Fixture(12), lib = try Library(data: f.folder, saves: false)
        lib.setCount(2)
        for n in 1...2 { lib.load("\(1000 + n)", to: n) }
        let s = Stand(StudioHome(lib: lib), NSSize(width: 1480, height: 946))
        let deck = lib.units[0], other = lib.units[1]
        f.wait(20) { deck.waveReady && other.waveReady }
        f.check("both songs are ready", deck.waveReady && other.waveReady && deck.duration > 119, "\(deck.duration) \(deck.error ?? "")")
        s.pump(0.3)

        func ask(_ o: NSObject, _ name: String) -> Any? {
            let s = NSSelectorFromString(name)
            return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() : nil
        }
        func act(_ o: NSObject, _ name: String) -> Bool {
            typealias Call = @convention(c) (NSObject, Selector) -> Bool
            let s = NSSelectorFromString(name)
            return o.responds(to: s) && unsafeBitCast(o.method(for: s), to: Call.self)(o, s)
        }
        func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 0.002 }
        for kind in ["overview", "detailed"] {
            guard let wave = s.find("Deck 1 \(kind) waveform") else { f.check("the \(kind) waveform is found", false); continue }
            func value() -> String { ask(wave, "accessibilityValue") as? String ?? "" }
            f.check("\(kind): adjustable", ask(wave, "accessibilityRole") as? String == "AXSlider", "\(ask(wave, "accessibilityRole") ?? "")")
            f.check("\(kind): the hint stays", (ask(wave, "accessibilityHelp") as? String)?.contains("seek") == true)
            deck.seek(0); s.pump(0.05)
            f.check("\(kind): the start", value() == "0 seconds, 2 minutes 0 seconds remaining", value())
            f.check("\(kind): back at the start stays", act(wave, "accessibilityPerformDecrement") && near(deck.position, 0), "\(deck.position)")
            f.check("\(kind): up is one bar", act(wave, "accessibilityPerformIncrement") && near(deck.position, 2), "\(deck.position)")
            deck.seek(59.25); s.pump(0.05)
            f.check("\(kind): four beats from any place", act(wave, "accessibilityPerformIncrement") && near(deck.position, 61.25), "\(deck.position)")
            f.check("\(kind): position and remaining time", value() == "1 minute 1 second, 59 seconds remaining", value())
            f.check("\(kind): down is one bar", act(wave, "accessibilityPerformDecrement") && near(deck.position, 59.25), "\(deck.position)")
            deck.seek(119.5); s.pump(0.05)
            f.check("\(kind): the end holds", act(wave, "accessibilityPerformIncrement") && deck.position <= deck.duration, "\(deck.position)")
            f.check("\(kind): the other deck stays", near(other.position, 0) && lib.active == 1, "\(other.position)")
            deck.seek(30); s.pump(0.05)
            for _ in 0..<40 { _ = ask(wave, "accessibilityValue"); _ = ask(wave, "accessibilityChildren"); deck.updateInfo(key: "8A", genre: "", title: "Again", artist: "One") }
            s.pump(0.4)
            f.check("\(kind): reading it moves nothing", near(deck.position, 30), "\(deck.position)")
        }
        if let two = s.find("Deck 2 overview waveform") {
            f.check("the second deck moves alone", act(two, "accessibilityPerformIncrement") && near(other.position, 2) && near(deck.position, 30) && lib.active == 2, "\(other.position) \(deck.position)")
        } else { f.check("the second deck is found", false) }
        for (seconds, words) in [(0, "0 seconds"), (1, "1 second"), (60, "1 minute 0 seconds"), (3_661, "1 hour 1 minute 1 second"), (7_200, "2 hours 0 minutes 0 seconds")] {
            f.check("spoken \(seconds)", WaveWords.time(seconds) == words, WaveWords.time(seconds))
        }
        f.check("odd values", WaveWords.place(.nan, of: 10).isEmpty && WaveWords.place(3, of: 0).isEmpty && WaveWords.place(99, of: 10) == "10 seconds, 0 seconds remaining")
        f.finish()
    }
}
