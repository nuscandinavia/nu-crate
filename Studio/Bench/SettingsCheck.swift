import AppKit
import AVFoundation
import SwiftUI
import StudioKit

@main struct SettingsBench {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        try Edition.prepare(making: false)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        CodexLink.shared.show(.ready, "ChatGPT account")
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        let lib = try Library()
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let size = NSHostingView(rootView: sheet).fittingSize
        func stand() -> Stand { Stand(sheet, size) }
        if words.first == "pitch" {
            let d = stand()
            d.press("Decks")
            d.expect("NU PITCH 1 by default", PitchEngine.saved == .one)
            if words.count > 1 { d.shot(words[1], "pitch", scale: 1) }
            UserDefaults.standard.set(PitchEngine.two.rawValue, forKey: PitchEngine.key)
            d.press("Audio"); d.press("Decks")
            d.expect("NU PITCH 2 stays across pages", PitchEngine.saved == .two)
            d.press("Reset this page")
            d.expect("reset restores NU PITCH 1", PitchEngine.saved == .one)
            d.press("Undo")
            d.expect("undo restores NU PITCH 2", PitchEngine.saved == .two)
            d.press("EQ mode ISO")
            d.expect("ISO saved", EQMode.saved == .iso)
            if words.count > 1 { d.shot(words[1], "iso", scale: 2) }
            d.press("EQ mode EQ")
            d.expect("EQ saved", EQMode.saved == .eq)
            precondition(d.failed == 0)
            return
        }
        if words.first == "fold" {
            let d = stand()
            func window() -> NSSize { NSHostingView(rootView: SettingsView(lib: lib)).fittingSize }
            let one = window()
            for page in SettingsPage.allCases {
                d.open(page, wait: 0.6)
                SettingsPage.wanted = page
                d.expect("\(page.rawValue) has the same window", window() == one, "\(window()) \(one)")
                SettingsPage.wanted = nil
                if page != .shortcuts { d.expect("\(page.rawValue) opens with nothing cut off", d.cut().isEmpty, d.cut().joined(separator: ", ")) }
                let clip = d.rig.scrollers().last, over = max(0, (clip?.documentView?.frame.height ?? 0) - (clip?.contentView.bounds.height ?? 0))
                print(page.rawValue, "content", Int(clip?.documentView?.frame.height ?? 0), "window", Int(clip?.contentView.bounds.height ?? 0))
                d.expect("\(page.rawValue) scrolls only for something", over < 1 || over > 60, "\(Int(over)) over")
                if words.count > 1 { d.shot(words[1], "fold-\(page)", scale: 1) }
            }
            saved.set(15, forKey: "studio.playDelay")
            d.press("Decks"); d.open(.browser, wait: 0.6)
            let long = (d.rig.scrollers().last?.documentView?.frame.height ?? 0) - (d.rig.scrollers().last?.contentView.bounds.height ?? 0)
            d.expect("Browser fits with Reset this page too", d.find("Reset this page") != nil && long < 1, "\(Int(long)) over")
            if words.count > 1 { d.shot(words[1], "fold-browser-reset", scale: 1) }
            print("size", Int(size.width), Int(size.height), "failed", d.failed)
            exit(d.failed == 0 ? 0 : 1)
        }
        if words.first == "levels" { levels(stand(), words[1]) }
        if words.first == "slide" { slide() }
        if words.first == "models" {
            let d = stand()
            d.open(.analysis, wait: 0.6)
            d.scroll(490)
            d.pump(0.4)
            d.shot(words[1], "analysis", scale: 1)
            d.open(.stems, wait: 0.6)
            d.shot(words[1], "stems", scale: 1)
            d.open(.data, wait: 0.6)
            d.shot(words[1], "files", scale: 1)
            exit(d.failed == 0 ? 0 : 1)
        }
        if words.first == "tempo" { tempo(stand(), words[1]) }
        if words.first == "shots" { shots(stand(), words[1]) } else { check(stand, lib) }
    }

    static func plan(_ used: Double = 15, name: String = "ChatGPT Plus", windows: Bool = true, pause: String? = nil) -> CodexPlan {
        let now = Int(Date().timeIntervalSince1970)
        return CodexPlan(name: name, plan: name == "API key" ? "" : "plus", windows: windows ? [.init(name: "5 hours", used: 22, minutes: 300, resets: now + 9_000), .init(name: "Week", used: used, minutes: 10_080, resets: now + 400_000)] : [],
                         efforts: ["low", "medium", "high", "xhigh"], pause: pause)
    }

    @MainActor static func levels(_ d: Stand, _ out: String) {
        let saved = UserDefaults.standard, meter = CodexMeter.shared, tag = ProcessInfo.processInfo.processName.lowercased().hasPrefix("ship") ? "public" : "private"
        func link(_ state: SecondPass.State, _ other: CodexLink.State, _ name: String, _ told: CodexPlan?) {
            SecondPass.shared.show(state); CodexLink.shared.show(other, name); meter.take(told)
        }
        func spot(_ view: NSView) -> NSView? { view is CodexSpot.Spot ? view : view.subviews.lazy.compactMap(spot).first }
        func shot(_ name: String) {
            d.pump(0.5)
            if let page = d.rig.scrollers().last?.documentView, let head = spot(d.rig.root) {
                let top = head.convert(head.bounds, to: page)
                d.scroll(max(0, (page.isFlipped ? top.minY : page.bounds.height - top.maxY) - 24))
            }
            d.pump(0.3)
            d.shot(out + "/" + tag, name)
        }
        let spent = studioURL("Data").appendingPathComponent("usage.json")
        try? Data(#"{"version":1,"rows":[],"seen":[0,0],"plan":"plus 10080","moved":[400000,6,14]}"#.utf8).write(to: spent)
        link(.ready, .ready, "ChatGPT account", plan())
        d.open(.analysis, wait: 0.6)
        d.expect("five stops", meter.stops.map(\.id) == ["local", "manual", "unsure", "always", "thorough"], "\(meter.stops.map(\.id))")
        meter.count(waiting: 340)
        for stop in meter.stops {
            saved.set(stop.id != CodexStop.off, forKey: CodexLink.key)
            if stop.id != CodexStop.off { saved.set(stop.id, forKey: CodexAsk.key) }
            shot(stop.id)
            print(stop.name, "|", stop.detail, "|", stop.figure, "|", stop.room, "|", stop.waiting, "|", stop.tokens, "|", stop.spoken)
        }
        saved.set(CodexAsk.usual.rawValue, forKey: CodexAsk.key)
        try? FileManager.default.removeItem(at: spent)
        meter.take(plan(1)); shot("first-week")
        try? Data(#"{"version":1,"rows":[],"seen":[0,0],"plan":"plus 10080","moved":[400000,6,14]}"#.utf8).write(to: spent)
        link(.ready, .ready, "ChatGPT account", plan(91, pause: "Automatic checks paused at 70% of the week."))
        shot("week-nearly-used")
        link(.ready, .ready, "ChatGPT account", plan(windows: false)); SecondPass.shared.show(.ready, costs: true); shot("credits")
        link(.ready, .ready, "ChatGPT account", nil); shot("reading")
        meter.take(nil, absent: true); shot("offline")
        link(.key, .ready, "API key", plan(name: "API key", windows: false)); shot("api-key")
        link(.signedOut, .signedOut, "", nil); shot("signed-out")
        link(.old, .missing, "", nil); shot("old")
        link(.missing, .missing, "", nil); shot("no-codex")
        try? FileManager.default.removeItem(at: spent)
        exit(d.failed == 0 ? 0 : 1)
    }

    @MainActor static func slide() {
        let saved = UserDefaults.standard, size = NSSize(width: 647, height: 240)
        saved.set(true, forKey: CodexLink.key)
        let d = Stand(CodexLevels { _ in true }.padding(.top, 60).frame(width: size.width, height: size.height, alignment: .top).background(.black).buttonStyle(.plain), size)
        func at(_ stop: Int, _ y: CGFloat = 78) -> NSPoint { NSPoint(x: 42 + CGFloat(stop) * (size.width - 84) / 4, y: size.height - 60 - y) }
        d.rig.window.styleMask = [.titled, .fullSizeContentView]; d.rig.window.setContentSize(size); d.rig.window.orderBack(nil); d.rig.window.becomeKey()
        func pump(_ t: Double) {
            let end = Date().addingTimeInterval(t)
            while Date() < end {
                if let e = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { NSApp.sendEvent(e) }
                CATransaction.flush()
            }
        }
        func send(_ type: NSEvent.EventType, _ at: NSPoint) {
            NSApp.postEvent(NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: d.rig.window.windowNumber, context: nil,
                                                      eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!, atStart: false)
            pump(0.05)
        }
        var level: String { CodexLink.on ? CodexAsk.saved.rawValue : CodexStop.off }
        send(.leftMouseDown, at(4)); send(.leftMouseUp, at(4)); pump(0.2)
        d.expect("a click on a stop chooses it", level == "thorough", level)
        send(.leftMouseDown, at(1, 101)); send(.leftMouseUp, at(1, 101)); pump(0.2)
        d.expect("a click on its name does too", level == "manual", level)
        send(.leftMouseDown, at(1))
        for n in 1...12 { send(.leftMouseDragged, NSPoint(x: at(1).x + (at(3).x - at(1).x - 20) * CGFloat(n) / 12, y: at(1).y)) }
        d.expect("a drag changes nothing before it ends", level == "manual", level)
        d.expect("but shows what the stop would do", says(CodexMeter.shared.stops[3].detail, in: d.rig.root))
        send(.leftMouseUp, NSPoint(x: at(3).x - 20, y: at(1).y)); pump(0.3)
        d.expect("it lands on the nearest stop", level == "always", level)
        send(.leftMouseDown, at(3)); for n in 1...6 { send(.leftMouseDragged, NSPoint(x: at(3).x, y: at(3).y - CGFloat(n) * 20)) }
        send(.leftMouseDragged, NSPoint(x: at(0).x, y: 10)); send(.leftMouseUp, NSPoint(x: at(0).x, y: 10)); pump(0.2)
        d.expect("letting go far away keeps the level", level == "always", level)
        send(.leftMouseDown, at(0)); send(.leftMouseUp, at(0)); pump(0.2)
        d.expect("the first stop is off", level == CodexStop.off, level)
        saved.set(CodexAsk.always.rawValue, forKey: CodexAsk.key); saved.set(true, forKey: CodexLink.key); pump(0.2)
        for (code, text, wanted) in [(124, "\u{F703}", "thorough"), (124, "\u{F703}", "thorough"), (123, "\u{F702}", "always"), (123, "\u{F702}", "unsure")] {
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                NSApp.postEvent(NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [.function, .numericPad], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: d.rig.window.windowNumber, context: nil,
                                                        characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: UInt16(code))!, atStart: false)
            }
            pump(0.2)
            d.expect("arrow \(code == 124 ? "right" : "left") gives \(wanted)", level == wanted, level)
        }
        let spoken = d.find(CodexLevels.name)?.perform(NSSelectorFromString("accessibilityValueDescription"))?.takeUnretainedValue() as? String ?? ""
        d.expect("the level is named and its value spoken", spoken.hasPrefix("Uncertain. Uncertain results, about ") && !spoken.contains("×"), spoken)
        d.shot(CommandLine.arguments.last!, "focused")
        exit(d.failed == 0 ? 0 : 1)
    }

    @MainActor static func bend(_ d: Stand, _ label: String, up: Bool) {
        let name = NSSelectorFromString(up ? "accessibilityPerformIncrement" : "accessibilityPerformDecrement")
        guard let hit = d.find(label), hit.responds(to: name) else { d.expect("\(label) can be moved", false); return }
        typealias Move = @convention(c) (NSObject, Selector) -> Bool
        _ = unsafeBitCast(hit.method(for: name), to: Move.self)(hit, name)
        d.pump(0.2)
    }

    @MainActor static func tempo(_ d: Stand, _ out: String) {
        let saved = UserDefaults.standard
        func set(_ low: Int, _ high: Int) { saved.set(low, forKey: TempoRange.low); saved.set(high, forKey: TempoRange.high); d.pump(0.4) }
        d.open(.analysis, wait: 0.6); d.scroll(440)
        set(70, 180); d.shot(out, "tempo-custom")
        set(120, 130); d.shot(out, "tempo-narrow")
        set(48, 255); d.shot(out, "tempo-wide")
        set(48, 58); d.shot(out, "tempo-left")
        saved.set(false, forKey: AnalysisSettings.grid); d.pump(0.4); d.shot(out, "tempo-off")
        saved.removeObject(forKey: AnalysisSettings.grid); saved.removeObject(forKey: TempoRange.low); saved.removeObject(forKey: TempoRange.high)
        d.press("Decks", wait: 1.2)
        SceneFocus.shared.hover("Section colors", true); d.pump(0.5); d.shot(out, "tones-off")
        d.scroll(330); d.press("Section colors", wait: 0.35)
        for n in 1...6 { SceneFocus.shared.hover("Section colors", true); d.pump(0.36); d.shot(out, "tones-\(n)") }
        d.press(WaveShape.full.name, wait: 0.4); SceneFocus.shared.hover("Section colors", true); d.pump(1.2); d.shot(out, "tones-full")
        SceneFocus.shared.rest(); d.pump(0.5); d.shot(out, "tones-rest")
        let counts = [87: 40, 100: 60, 124: 120, 128: 180, 140: 200, 172: 300, 174: 700, 200: 20]
        let view = VStack(spacing: 30) {
            TempoRuler(low: 98, high: 195, counts: counts, at: .constant(87)) { _ in }
            TempoRuler(low: 98, high: 195, counts: [:], at: .constant(nil)) { _ in }
        }.padding(28).frame(width: 703).background(.black).foregroundStyle(.white).preferredColorScheme(.dark)
        let tile = Stand(view, NSHostingView(rootView: view).fittingSize)
        tile.pump(0.4); tile.shot(out, "tempo-hover")
        exit(0)
    }

    @MainActor static func shots(_ d: Stand, _ out: String) {
        let saved = UserDefaults.standard
        for page in SettingsPage.allCases { d.open(page); d.pump(page == .analysis ? 9 : 0.8); d.shot(out, "\(page)") }
        d.press("Decks"); d.press("Decks 4"); d.press("Tempo range ±16%"); d.shot(out, "decks-changed")
        d.press("Reset this page"); d.shot(out, "decks-reset")
        d.press("Hot cue quantize"); d.shot(out, "decks-no-wait"); d.press("Hot cue quantize")
        d.open(.shortcuts); d.scroll(420); d.shot(out, "shortcuts-lower")
        d.press("Analysis", wait: 0.9); d.moment(out, "play-1")
        d.pump(1.75); d.shot(out, "play"); d.moment(out, "play-2")
        d.pump(0.5); d.moment(out, "play-3")
        d.pump(3.4); d.moment(out, "play-4")
        d.pump(2.2); d.shot(out, "analysis"); d.shot(out, "analysis-1x", scale: 1)
        for step in CueProfile.all[0].steps.enumerated() { d.press("Step \(step.offset + 1), \(step.element.title)", wait: 1.6); d.shot(out, "step-\(step.offset + 1)") }
        for cue in CueProfile.all[0].hot where "BDFG".contains(cue.slot) {
            d.press("Hot cue \(cue.slot), \(cue.title)"); d.shot(out, "cue-\(cue.slot)")
            d.press("Hot cue \(cue.slot), \(cue.title)")
        }
        d.scroll(420); d.shot(out, "analysis-lower")
        d.scroll(2000); d.shot(out, "analysis-end")
        d.scroll(0)
        saved.set(false, forKey: AnalysisSettings.memory); d.pump(0.4); d.shot(out, "memory-off"); saved.removeObject(forKey: AnalysisSettings.memory)
        saved.set(false, forKey: AnalysisSettings.enabled); d.pump(0.6); d.shot(out, "off"); d.scroll(420); d.shot(out, "off-lower")
        saved.removeObject(forKey: AnalysisSettings.enabled)
        let tiles = VStack(spacing: 24) {
            StemChoice(missing: { $0 == .spleeter ? "Spleeter is not installed." : nil }, seconds: { _ in 48 })
            StemChoice(missing: { _ in "A part of NU CRATE is missing. Install it again." })
            StemChoice(seconds: { $0 == .demucs ? 104 : 9 })
        }.padding(20).frame(width: 676)
            .background(.black).foregroundStyle(.white).buttonStyle(.plain).preferredColorScheme(.dark)
        Stand(tiles, NSSize(width: 676, height: 500)).shot(out, "stems-missing")
        exit(0)
    }

    @MainActor static func check(_ stand: () -> Stand, _ lib: Library) {
        // Preview libraries omit the file writer and its settings by default.
        lib.files = FileTags(folder: FileManager.default.temporaryDirectory.appendingPathComponent("filetags"), allowed: { _ in false })
        let d = stand(), saved = UserDefaults.standard
        cost(d)
        if AnalysisEngine.included { clicks(d) }
        profiles(d)
        outputs(d)
        backup(d)
        func flips(_ page: SettingsPage, _ items: [(String, String, Bool)]) {
            d.open(page)
            for (label, key, start) in items {
                d.press(label)
                d.expect("\(label) writes \(key)", saved.object(forKey: key) as? Bool == !start)
                d.press(label)
                d.expect("\(label) and back", saved.object(forKey: key) as? Bool == start)
            }
        }
        func picks(_ items: [(String, String, NSObject)]) {
            for (label, key, value) in items { d.press(label); d.expect("\(label) writes \(key)", value.isEqual(saved.object(forKey: key))) }
        }
        flips(.decks, [("Hot cue pads", "studio.showPads", true), ("Load lock on playing decks", "studio.protectPlaying", false), ("Master tempo on launch", "studio.keyLock", true), ("Hot cue quantize", "studio.cueWaits", true),
                        ("Center mixer", "studio.showMixer", true), ("Crossfader", "studio.crossfader", true), ("16-bar guides in overview", "studio.ghostCues", true)])
        d.press("Crossfader"); d.press("Hot cue pads")
        d.expect("crossfader and pads reach the decks", lib.units.allSatisfy { !$0.crossfaderEnabled && !$0.showPads })
        picks([("Tempo range ±16%", "studio.tempoRange", 16 as NSNumber), ("Quantize to 1 bar", "studio.quantizeBeats", 4 as NSNumber), ("Beat jump 4 bars", BeatJump.key, 4 as NSNumber), ("Zoom in", "studio.zoom", 2 as NSNumber)])
        d.press("Longer margin"); d.expect("the margin grows by 10", saved.object(forKey: "studio.cueGrace") as? Double == 70 && d.value("Longer margin")?.lowercased() == "70 ms", d.value("Longer margin") ?? "no value")
        for _ in 0..<9 { d.press("Longer margin", wait: 0.05) }
        d.expect("the margin stops at 150", saved.object(forKey: "studio.cueGrace") as? Double == 150)
        for _ in 0..<16 { d.press("Shorter margin", wait: 0.05) }
        d.expect("the margin ends at Off", saved.object(forKey: "studio.cueGrace") as? Double == 0 && d.value("Longer margin")?.lowercased() == "off")
        d.press("Hot cue quantize"); d.press("Longer margin")
        d.expect("the margin rests while cues do not wait", saved.object(forKey: "studio.cueGrace") as? Double == 0)
        d.expect("zoom reaches the decks", lib.units.allSatisfy { $0.zoomLevel == 2 }, "\(lib.units.map(\.zoomLevel))")
        d.press("Decks 4"); d.expect("four decks", lib.count == 4)
        d.press("Reset this page", wait: 0.5)
        d.expect("reset clears every deck setting", SettingsDefaults.changed(.decks).isEmpty && lib.count == 2 && lib.units.allSatisfy { $0.crossfaderEnabled && $0.showPads && $0.zoomLevel == 1 })
        d.press("Undo", wait: 0.5)
        d.expect("undo brings them back", saved.integer(forKey: "studio.tempoRange") == 16 && saved.object(forKey: "studio.cueGrace") as? Double == 0 && saved.object(forKey: "studio.cueWaits") as? Bool == false && lib.count == 4 && lib.units.allSatisfy { !$0.crossfaderEnabled && !$0.showPads && $0.zoomLevel == 2 })
        d.press("Reset this page", wait: 0.5)

        flips(.audio, [("Auto gain", Loudness.key, false), ("Limiter", MasterLimiter.key, true)])
        picks([("Headroom None", "studio.headroom", 0 as NSNumber)])
        d.press("Reset this page")

        let own = [(String, String, Bool)]()
        if AnalysisEngine.included {
            flips(.analysis, [("Beatgrid", AnalysisSettings.grid, true), ("Key", AnalysisSettings.key, true), ("Hot cues", AnalysisSettings.hot, true), ("Memory cues", AnalysisSettings.memory, true),
                               ("Auto-analyze tracks without cues", AnalysisSettings.auto, false)]
                  + own + [("Local analysis", AnalysisSettings.enabled, true)])
            picks([("Existing cues Replace", AnalysisSettings.ask, false as NSNumber), ("Spleeter", StemModel.key, "spleeter" as NSString)])
            d.expect("stem model is read back", StemModel.current == .spleeter)
        } else { d.open(.analysis) }
        if AnalysisEngine.included {
            let usual = TempoRange.usual
            d.expect("the BPM range starts at the usual one", !TempoRange.own && TempoRange.current == usual)
            bend(d, "Lower BPM limit", up: false)
            d.expect("a moved limit makes it custom", TempoRange.own && TempoRange.current == usual.lowerBound - 1...usual.upperBound, "\(TempoRange.current)")
            bend(d, "Upper BPM limit", up: true)
            d.expect("both limits move", TempoRange.current == usual.lowerBound - 1...usual.upperBound + 1, "\(TempoRange.current)")
            d.press("BPM range Custom")
            d.expect("Custom keeps the range", TempoRange.current == usual.lowerBound - 1...usual.upperBound + 1)
            d.press("BPM range " + (TempoRange.rekordbox == nil ? "Standard" : "Rekordbox") + " \(usual.lowerBound) to \(usual.upperBound)")
            d.expect("the usual range comes back", !TempoRange.own && TempoRange.current == usual)
            d.press("BPM range Custom"); bend(d, "Lower BPM limit", up: true)
            d.expect("Custom starts from the usual range", TempoRange.current == usual.lowerBound + 1...usual.upperBound, "\(TempoRange.current)")
        }
        d.expect("Codex starts off", !CodexLink.on && !saved.bool(forKey: CodexLink.key))
        SecondPass.shared.show(.ready); d.pump(0.2)
        bend(d, CodexLevels.name, up: true)
        d.expect("one step up turns Codex on, on request only", CodexLink.on && saved.bool(forKey: CodexLink.key) && CodexAsk.saved == .manual, CodexAsk.saved.rawValue)
        bend(d, CodexLevels.name, up: true)
        d.expect("the next step asks about uncertain tracks", CodexAsk.saved == .unsure, CodexAsk.saved.rawValue)
        bend(d, CodexLevels.name, up: true); bend(d, CodexLevels.name, up: true); bend(d, CodexLevels.name, up: true)
        d.expect("the last stop is the end", CodexAsk.saved == .thorough, CodexAsk.saved.rawValue)
        for _ in 0..<4 { bend(d, CodexLevels.name, up: false) }
        d.expect("the first stop turns Codex off", !CodexLink.on && CodexAsk.saved == .manual)
        for _ in 0..<2 { bend(d, CodexLevels.name, up: true) }
        d.expect("the level takes no focus", !(d.rig.window.firstResponder is NSTextView))
        if AnalysisEngine.included {
            d.press("Local analysis")
            d.press(StemModel.demucs.name)
            d.expect("off disables the rest", StemModel.current == .spleeter)
            d.press("Reset this page")
        }
        d.expect("reset clears every analysis setting", SettingsDefaults.changed(.analysis).isEmpty)
        d.expect("and keeps Codex connected", CodexLink.on && CodexAsk.saved == .unsure)

        d.expect("play marks default to 20 seconds in the mix", PlayRule.saved == PlayRule(seconds: 20, faderOnly: true))
        flips(.browser, [("Fader up only", PlayRule.fader, true), ("Key highlights", "studio.keyHighlights", true), ("Relative major and minor", "studio.showRelative", true),
                          ("Neighboring keys", "studio.showAdjacent", true)])
        picks([("Keys Musical", CueKernel.notation, false as NSNumber), ("Whole cover", "studio.artFill", false as NSNumber), ("Larger", "studio.rowHeight", 49 as NSNumber)])
        let slider = d.find("Mark played after"), increment = NSSelectorFromString("accessibilityPerformIncrement")
        if let slider, slider.responds(to: increment) {
            typealias Move = @convention(c) (NSObject, Selector) -> Bool
            _ = unsafeBitCast(slider.method(for: increment), to: Move.self)(slider, increment)
            d.pump(0.3)
        }
        d.expect("the slider changes the delay", PlayRule.saved.seconds > 20, "\(PlayRule.saved.seconds)")
        d.press("Fader up only")
        d.press("Reset this page")
        d.expect("reset restores 20 seconds in the mix", PlayRule.saved == PlayRule(seconds: 20, faderOnly: true))
        d.open(.shortcuts); d.scroll(200)
        d.open(.browser); d.open(.shortcuts, wait: 0.4)
        d.expect("a page keeps its scroll", d.rig.scrollers().last?.contentView.bounds.minY == 200, "\(d.rig.scrollers().last?.contentView.bounds.minY ?? -1)")
        d.press("Decks"); d.press("Controls", wait: 0.4)
        d.expect("a section opens on the part it was left on, at its place", d.find("Shortcuts " + ShortcutTables.name) != nil && d.rig.scrollers().last?.contentView.bounds.minY == 200)
        d.press("Library")
        d.press("Fader up only"); d.open(.data)
        d.expect("the reset belongs to the part shown", d.find("Reset this page") == nil)
        d.expect("file writing starts on", FileTags.on && SettingsDefaults.changed(.data).isEmpty)
        d.press("Write edits into the files")
        d.expect("file writing can be turned off", !FileTags.on && SettingsDefaults.changed(.data)[FileTags.key] as? Bool == false)
        do { try Edition.prepare(making: false) } catch { d.expect("startup preferences load", false, error.localizedDescription) }
        d.expect("startup keeps a saved opt-out", !FileTags.on)
        d.press("Reset this page")
        d.expect("reset turns file writing back on", FileTags.on && SettingsDefaults.changed(.data).isEmpty)
        d.open(.browser); d.press("Reset this page")
        d.expect("and still clears its own", SettingsDefaults.changed(.browser).isEmpty)
        d.expect("eight entries at most", SettingsSection.allCases.count == 8 && Set(SettingsPage.allCases).count == SettingsPage.allCases.count)
        for page in SettingsPage.allCases {
            SettingsPage.wanted = page
            let shown = Stand(SettingsView(lib: lib).background(.black).buttonStyle(.plain), SettingsView.size), section = SettingsSection(page)
            shown.pump(0.3)
            func chosen(_ label: String) -> Bool {
                guard let hit = shown.find(label), hit.responds(to: NSSelectorFromString("isAccessibilitySelected")) else { return false }
                return hit.value(forKey: "isAccessibilitySelected") as? Bool == true
            }
            shown.expect("\(page) opens when it is wanted", chosen(section.rawValue) && (section.pages.count == 1 || chosen(section.rawValue + " " + page.rawValue)) && SettingsPage.wanted == nil)
            shown.expect("\(page) takes no focus", !(shown.rig.window.firstResponder is NSTextView))
            d.failed += shown.failed
        }
        let again = stand()
        again.pump(0.4)
        again.expect("settings open on Analysis, at the top", again.find("Local analysis") != nil && again.find("Shortcuts " + ShortcutTables.name) == nil && again.rig.scrollers().last!.contentView.bounds.minY <= 0, "\(again.rig.scrollers().last!.contentView.bounds.minY)")
        let listed = (ShortcutTables.decks + ShortcutTables.upper + ShortcutTables.rest).flatMap(\.keys).compactMap { $0 }
        let total = listed.map { $0.components(separatedBy: ", ").count }.reduce(0, +)
        d.expect("shortcuts list every key once", total == SplitKeys.shown.count && ShortcutTables.decks.contains { !$0.keys.contains(nil) }, "\(total) of \(SplitKeys.shown.count)")
        print("failed", d.failed + again.failed)
        exit(d.failed + again.failed == 0 ? 0 : 1)
    }

    @MainActor static func profiles(_ d: Stand) {
        let profile = CueProfile.all[0], track = ProfileTrack.example, bar = track.bar
        func kernel(_ plan: ProfilePlan, _ track: ProfileTrack) -> CuePlan? {
            CueKernel.plan(bpm: track.bpm, first: 0, duration: Double(track.bars) * bar, hot: plan.hot.mapValues { Double($0) * bar },
                           memory: plan.memory.map { Double($0) * bar }, vocals: track.vocals.map { [Double($0.lowerBound) * bar, Double($0.upperBound) * bar] })
        }
        func bars(_ seconds: [Double]) -> [Int] { seconds.map { Int(($0 / bar).rounded()) } }
        let tracks = [track] + [(48, 128, 176, 224, 0), (32, 112, 160, 208, 0), (49, 129, 177, 225, 1), (34, 114, 162, 210, 2), (64, 160, 224, 272, 0), (16, 96, 144, 192, 0), (10, 90, 138, 186, 0), (13, 93, 141, 190, 2), (8, 88, 136, 184, 0), (7, 87, 135, 183, 0)].map { c, e, h, n, x in
            ProfileTrack(bpm: 174, bars: n, anchors: ["drop1": c, "drop2": e, "outro": h], extensions: x == 0 ? [:] : ["drop1": x, "drop2": x], vocals: [])
        }
        for track in tracks {
            let plan = ProfilePlan(profile, on: track), real = kernel(plan, track)
            d.expect("example cues match the planner", real.map { bars($0.memory) } == plan.memory && real.map { $0.hot.mapValues { Int(($0 / bar).rounded()) } } == plan.hot,
                     "\(plan.memory) planner \(real.map { bars($0.memory) } ?? [])")
        }
        let plan = ProfilePlan(profile, on: track), real = kernel(plan, track)
        d.expect("vocal colors match the planner", Set(real?.pinkHot ?? []) == Set(plan.hot.keys.filter { plan.voiced(plan.hot[$0]!, among: plan.memory, on: track) })
                 && real.map { bars($0.pinkMemory) } == plan.memory.filter { plan.voiced($0, among: plan.memory, on: track) }, "\(real?.pinkHot ?? [])")
        func edited(_ change: (inout [String: Any]) -> Void) -> CueProfile {
            var raw = try! JSONSerialization.jsonObject(with: Data(contentsOf: studioURL("Profiles/ZK.json"))) as! [String: Any]
            change(&raw)
            return try! JSONDecoder().decode(CueProfile.self, from: JSONSerialization.data(withJSONObject: raw))
        }
        let shy = tracks.suffix(4).map { ProfilePlan(profile, on: $0).hot["B"] }
        d.expect("a short intro has no B", shy == [nil, nil, nil, nil], "\(shy)")
        let marked = zip(tracks.suffix(4), [2, 3, 0]).map { ProfilePlan(profile, on: $0).memory.contains($1) }
        d.expect("a short intro gets a memory cue 8 bars before C", marked == [true, true, true], "\(marked)")
        func song(_ c: Int, _ e: Int?, _ h: Int?) -> ProfilePlan {
            var anchors = ["drop1": c]; anchors["drop2"] = e; anchors["outro"] = h
            return ProfilePlan(profile, on: ProfileTrack(bpm: 174, bars: 217, anchors: anchors, extensions: [:], vocals: []))
        }
        let tight = song(33, 57, 65), loose = song(33, 58, 67), open = song(33, 97, nil), single = song(33, nil, nil)
        d.expect("D and H need more than 8 bars", tight.hot.keys.sorted() == ["A", "B", "C", "E"] && tight.memory.contains(41) && tight.memory.contains(65) && loose.hot.keys.sorted() == ["A", "B", "C", "D", "E", "H"], "\(tight.hot) \(loose.hot)")
        d.expect("H without an outro is 16 bars before the end", open.hot["H"] == 201 && single.hot["H"] == 201, "\(open.hot) \(single.hot)")
        let short = edited { raw in
            raw["phrase"] = 8
            raw["hot"] = (raw["hot"] as! [[String: Any]]).filter { $0["slot"] as? String != "F" }.map { rule in rule.merging(rule["bars"] == nil ? [:] : ["bars": -8]) { $1 } }
        }
        let brief = ProfilePlan(short, on: track)
        d.expect("another profile gives other cues", brief.hot["B"] == 40 && brief.hot["A"] == 32 && brief.hot["D"] == 104 && brief.hot["F"] == nil && short.steps[1].title == "8-bar count-back", "\(brief.hot)")
        let few = edited { raw in raw["memory"] = ["limit": 4, "onHotCues": false, "onExtensions": true, "fill": [16]] }
        d.expect("memory rules are followed", ProfilePlan(few, on: track).memory.count <= 4, "\(ProfilePlan(few, on: track).memory)")
        for step in profile.steps { print("    ", step.title, "|", step.detail) }
        for cue in profile.hot { print("    ", cue.slot, cue.title, "|", profile.rule(cue)) }
    }

    @MainActor static func cost(_ d: Stand) {
        func frames(_ t: Double) -> (Int, Double) {
            let end = Date().addingTimeInterval(t), c = cpu()
            var count = 0
            while Date() < end {
                let next = Date(timeIntervalSinceNow: 1.0 / 60)
                while Date() < next { RunLoop.main.run(mode: .default, before: next) }
                d.rig.root.layoutSubtreeIfNeeded()
                CATransaction.flush()
                count += 1
            }
            return (count, Double(cpu() - c) / 1e6)
        }
        let rest = frames(2)
        d.press("Analysis", wait: 0)
        let play = frames(9), idle = frames(2)
        d.expect("the demonstration rests when it is done", idle.1 / 2 < rest.1 / 2 + 25,
                 String(format: "main thread: %.0f ms a second while it plays, %.1f after, %.1f before, %.2f ms a frame", play.1 / 9, idle.1 / 2, rest.1 / 2, play.1 / Double(play.0)))
    }

    @MainActor static func clicks(_ d: Stand) {
        guard let scene = d.scene else { return d.expect("the demonstration is there", false) }
        var swept: CGFloat { (scene.layer?.sublayers?[1].presentation()?.bounds.width ?? 0) / scene.bounds.width }
        func click() {
            let at = scene.convert(NSPoint(x: scene.bounds.midX, y: scene.bounds.midY), to: nil)
            guard let hit = d.rig.root.hitTest(at) else { return }
            for (kind, send) in [(NSEvent.EventType.leftMouseDown, hit.mouseDown), (.leftMouseUp, hit.mouseUp)] {
                send(NSEvent.mouseEvent(with: kind, location: at, modifierFlags: [], timestamp: 0, windowNumber: d.rig.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!)
            }
            d.pump(0.9)
        }
        d.expect("it rests on the finished picture", swept == 1)
        click()
        d.expect("a click on the waveform plays it again", swept > 0.1 && swept < 0.9, String(format: "%.2f swept, Reduce Motion %@", swept, NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? "on" : "off"))
        d.press("Step 2, \(CueProfile.all[0].steps[1].title)")
        d.expect("a step stops the play and shows that far", swept == 1)
        UserDefaults.standard.set(false, forKey: AnalysisSettings.enabled); d.pump(0.4)
        click()
        d.expect("nothing plays while analysis is off", swept == 1)
        UserDefaults.standard.removeObject(forKey: AnalysisSettings.enabled); d.pump(0.9)
        d.expect("turning it on plays it", swept > 0.1 && swept < 0.9, String(format: "%.2f", swept))
    }

    @MainActor static func outputs(_ d: Stand) {
        let saved = UserDefaults.standard
        let desk = AudioOutput(id: 11, uid: "desk", name: "Speakers"), card = AudioOutput(id: 12, uid: "card", name: "Mixer")
        var here = [desk, card], calls = 0
        let audio = AudioOutputs(read: { (here, 11) }, opens: { _ in true })
        audio.changed = { calls += 1 }
        audio.refresh()
        d.expect("system default asks for nothing", audio.wanted == nil && calls == 0 && audio.standard == "Speakers" && saved.object(forKey: AudioOutputs.key) == nil)
        here = [desk]; audio.refresh(); here = [desk, card]; audio.refresh()
        d.expect("unrelated devices come and go without a reroute on system default", calls == 0)
        var losses = 0
        let monitor = AudioOutputs(read: { (here, 11) }, inputs: { [] }, opens: { _ in true })
        monitor.masterChanged = { losses += 1 }
        monitor.refresh()
        here = [card]; monitor.refresh(); here = [desk, card]; monitor.refresh()
        d.expect("losing the actual master invalidates its preview once", losses == 1)
        audio.choose("card"); d.pump(0.1)
        d.expect("a choice is saved and routed once", audio.wanted == 12 && calls == 1 && saved.string(forKey: AudioOutputs.key) == "card")
        here = [desk]; audio.refresh()
        d.expect("unplugging falls back and keeps the choice", audio.wanted == nil && calls == 2 && audio.missing == "Mixer" && saved.string(forKey: AudioOutputs.key) == "card")
        here = [desk, AudioOutput(id: 40, uid: "card", name: "Mixer")]; audio.refresh(); d.pump(0.1)
        d.expect("the choice returns under a new device number", audio.wanted == 40 && calls == 3 && audio.missing == nil)
        let next = AudioOutputs(read: { (here, 11) }, opens: { _ in true })
        next.refresh(); d.pump(0.1)
        d.expect("the choice survives a relaunch", next.wanted == 40)
        audio.choose("")
        d.expect("system default clears the keys", audio.wanted == nil && calls == 4 && saved.object(forKey: AudioOutputs.key) == nil && saved.object(forKey: AudioOutputs.nameKey) == nil)

        let gate = DispatchSemaphore(value: 0)
        let slow = AudioOutputs(read: { (here, 11) }, opens: { if $0 == 40 { gate.wait() }; return true }, patience: 0.3)
        var told = 0
        slow.changed = { told += 1 }
        slow.choose("card"); d.pump(0.1)
        d.expect("an output that does not answer is never used", slow.wanted == nil && told == 0 && !slow.refused)
        d.pump(0.4)
        d.expect("and is reported after the time limit", slow.wanted == nil && told == 1 && slow.refused)
        slow.refresh(); d.pump(0.1); gate.signal(); d.pump(0.1)
        d.expect("a late answer changes nothing", slow.wanted == nil && told == 1 && slow.refused)
        slow.choose("desk"); d.pump(0.1)
        d.expect("another output works after that", slow.wanted == 11 && told == 2 && !slow.refused)
        slow.giveUp()
        d.expect("an output that keeps restarting is dropped", slow.wanted == nil && slow.refused)
        slow.refresh(); d.pump(0.1)
        d.expect("and not tried again by itself", slow.wanted == nil)
        slow.choose("")

        let real = AudioHardware.outputs(), standard = AudioHardware.standard()
        d.expect("this Mac lists outputs", !real.isEmpty && real.contains { $0.id == standard } && Set(real.map(\.uid)).count == real.count, "\(real.count) found")
        let live = AudioOutputs()
        live.refresh()
        let plain = AVAudioEngine()
        d.expect("system default leaves the engine alone", live.route(plain) == nil)
        if let device = real.first(where: { $0.id == standard }) {
            live.choose(device.uid); d.pump(0.5)
            let engine = AVAudioEngine(), id = live.route(engine), format = engine.outputNode.outputFormat(forBus: 0)
            d.expect("an engine opens on the chosen device", id == device.id && engine.outputNode.auAudioUnit.deviceID == device.id && format.sampleRate > 0 && format.channelCount > 0 && !engine.isRunning && !live.refused,
                     "\(Int(format.sampleRate)) Hz, \(format.channelCount) channels")
            live.choose("")
        }
        d.expect("the Mac's own output is unchanged", AudioHardware.standard() == standard)
    }

    @MainActor static func backup(_ d: Stand) {
        let files = FileManager.default, folder = files.temporaryDirectory.appendingPathComponent("nu-crate-backup-\(UUID().uuidString)")
        try! files.createDirectory(at: folder.appendingPathComponent("analysis"), withIntermediateDirectories: true)
        defer { try? files.removeItem(at: folder) }
        for name in ["changes.json", "playlists.json", "smart-lists.json", "plays.log", "catalog.json", "sets.json", "smart.json"] { try! Data("[]".utf8).write(to: folder.appendingPathComponent(name)) }
        let backup = SettingsBackup(folder: folder)
        d.expect("no backup at first", backup.all.isEmpty)
        let a = try! backup.make(at: Date(timeIntervalSince1970: 1_000_000)), b = try! backup.make(at: Date(timeIntervalSince1970: 2_000_000))
        let names = try! files.contentsOfDirectory(atPath: a.path).sorted()
        d.expect("a backup holds changes and playlists", names == ["backup.json", "changes.json", "playlists.json", "plays.log", "settings.plist", "smart-lists.json"], "\(names)")
        d.expect("newest first", backup.all.map(\.url.lastPathComponent) == [b, a].map(\.lastPathComponent))
        d.expect("a clash leaves nothing behind", (try? backup.make(at: Date(timeIntervalSince1970: 2_000_000))) == nil && (try! files.contentsOfDirectory(atPath: folder.appendingPathComponent("Backups").path)).count == 2)
    }
}
