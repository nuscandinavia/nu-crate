import AppKit
import SwiftUI
import StudioKit

@MainActor private var home: NSWindow?

final class BoardApp: NSApplication {
    override var mainWindow: NSWindow? { MainActor.assumeIsolated { home } }
}
final class BoardWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

@main struct Shortcuts {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = BoardApp.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!, plans = KeyboardPlans.shared, editor = ShortcutEditor.shared
        let f = try Fixture(60), file = f.folder.appendingPathComponent("keyboard.json"), lib = try f.library()
        let map = KeyboardLayout.types("com.apple.keylayout.US")
        let real = studioURL("Data/keyboard.json"), untouched = try? Data(contentsOf: real)
        f.check("previews start on ZK without a file", plans.template == .zk && plans.state.moved.isEmpty)
        plans.open(file)
        plans.arrange(map)
        f.check("the keys of stems rest while stems are off", plans.command(KeyStroke(.option, "2")) == nil)
        plans.rest("stem", false)
        lib.setCount(2)
        let window = BoardWindow(contentRect: NSRect(origin: .zero, size: NSSize(width: 1500, height: 946)), styleMask: .borderless, backing: .buffered, defer: false)
        struct Host: View {
            @ObservedObject var lib: Library
            var body: some View { DeckPanel(decks: lib.visible, active: $lib.active).studioFocusBoundary {} }
        }
        let host = NSHostingView(rootView: Host(lib: lib))
        host.safeAreaRegions = []
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(NSSize(width: 1500, height: 946))
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        home = window
        let keys = SplitKeys()
        func pump(_ t: Double = 0.1) {
            let end = Date().addingTimeInterval(t)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004)); host.layoutSubtreeIfNeeded(); CATransaction.flush() }
        }
        func event(_ type: NSEvent.EventType, _ text: String, again: Bool = false, in place: NSWindow? = nil) -> NSEvent {
            let stroke = KeyStroke(text), code = plans.codes[stroke.key] ?? 200
            return NSEvent.keyEvent(with: type, location: .zero, modifierFlags: stroke.flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: (place ?? window).windowNumber,
                                    context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: again, keyCode: code)!
        }
        @discardableResult func down(_ text: String, again: Bool = false) -> Bool { keys.handle(event(.keyDown, text, again: again), lib) }
        @discardableResult func up(_ text: String) -> Bool { keys.handle(event(.keyUp, text), lib) }
        func press(_ text: String) { down(text); up(text); pump(0.06) }
        pump(1)

        let hands = MidiCommands(lib, plans.commands.map(\.act), KeyCommands.hands)
        f.check("every command does something", plans.commands.allSatisfy { hands.connected($0.act) }, plans.commands.filter { !hands.connected($0.act) }.map(\.name).joined(separator: ", "))
        f.check("every command has words", plans.commands.allSatisfy { !$0.long.isEmpty && !$0.title.isEmpty })

        var fired = [(Int, Bool)]()
        keys.spy = { fired.append(($0, $1)) }
        func said() -> String { fired.map { plans.commands[$0.0].name + ($0.1 ? "" : " up") }.joined(separator: ", ") }
        func every(_ name: String) {
            var wrong = [String](), count = 0
            var used = Set<KeyStroke>()
            for (at, command) in plans.commands.enumerated() {
                for text in plans.live(at) {
                    used.insert(KeyStroke(text))
                    count += 1
                    fired = []
                    let took = down(text), again = down(text, again: true), gone = up(text)
                    let want = [(at, true)] + (command.repeats ? [(at, true)] : []) + [(at, false)]
                    let settings = command.name == "settings"
                    let rows = command.anywhere
                    if !took || !again || !settings && !rows && (!gone || !fired.elementsEqual(want, by: ==)) || (settings || rows) && !fired.allSatisfy({ $0 == (at, true) }) || fired.isEmpty { wrong.append("\(command.name) \(text): \(said())") }
                }
            }
            f.check("\(name): each of \(count) keys does its own thing once", wrong.isEmpty && count > 80, wrong.joined(separator: "; "))
            fired = []
            var free = 0
            for key in plans.codes.keys where key != "escape" {
                for flags in [NSEvent.ModifierFlags(), .shift, .option, .command, .control, [.shift, .command], [.option, .command]] {
                    let stroke = KeyStroke(flags, key)
                    if used.contains(stroke) || stroke.plainer.map(used.contains) == true { continue }
                    free += 1
                    down(stroke.text); up(stroke.text)
                }
            }
            f.check("\(name): \(free) free keys do nothing", fired.isEmpty, said())
            let field = NSTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 30))
            host.addSubview(field)
            window.makeFirstResponder(field)
            for key in used { down(key.text); up(key.text) }
            f.check("\(name): typing leaves the decks alone", window.firstResponder === field && fired.allSatisfy { ["rows.larger", "rows.smaller", "settings"].contains(plans.commands[$0.0].name) }, said())
            window.makeFirstResponder(nil)
            field.removeFromSuperview()
            fired = []
            lib.panel = .manager
            for key in used { down(key.text); up(key.text) }
            lib.panel = nil
            f.check("\(name): an open panel stops every key", fired.isEmpty, said())
        }
        every("ZK")
        let first = plans.entries.count, below = plans.commands.indices.filter { plans.commands[$0].deck < 3 }
        let two = below.map(plans.live)
        lib.setCount(4)
        every("ZK, four decks")
        f.check("ZK has the same keys with two and with four decks", below.map(plans.live) == two && plans.entries.count == first && below.allSatisfy { plans.live($0).count == plans.keys($0).count }, "\(first) \(plans.entries.count)")
        for count in [4, 2] {
            lib.setCount(count)
            fired = []
            for text in ["shift + spacebar", "shift + 1", "shift + s", "shift + cursor left", "shift + n", "shift + ;", "shift + 0", "shift + o", "ctrl + shift + s", "`", "a", "6"] { down(text) ; up(text) }
            f.check("\(count) decks: Shift is decks 3 and 4", fired.filter(\.1).map { plans.commands[$0.0].name } == ["play.3", "hotcue.a.3", "jump.back.3", "load.3", "play.4", "cue.4", "hotcue.e.4", "memory.next.4", "jump.small.back.1", "headphone.toggle.1", "cue.1", "hotcue.a.2"], said())
            fired = []
            for text in ["`", "/", "z", ".", "x", ","] { for key in [text, "shift + " + text] { down(key); up(key) } }
            f.check("\(count) decks: the third row", fired.filter(\.1).map { plans.commands[$0.0].name } == ["headphone.toggle", "memory.show", "hotcue.panel.c"].flatMap { name in [1, 3, 2, 4].map { "\(name).\($0)" } }, said())
        }
        editor.choose(.rekordbox)
        every("REKORDBOX")
        editor.choose(.user)
        f.check("USER starts as REKORDBOX", plans.state.moved.isEmpty && plans.keys(plans.at("play.1")!) == ["z"] && plans.keys(plans.at("cue.2")!) == ["h"])
        every("USER")
        editor.start(.zk)
        f.check("USER can start from ZK", plans.template == .user && plans.entries.count == first && plans.keys(plans.at("play.1")!) == ["spacebar", "v"] && plans.state.undo)
        every("USER from ZK")
        editor.undo()
        f.check("and that can be undone", plans.keys(plans.at("play.1")!) == ["z"])

        fired = []
        func shown() -> Bool { plans.uses[KeyboardPlan.slot("9", .command)] != nil && ShortcutTables.decks.contains { $0.code == "14" } }
        let seen = shown()
        plans.rest("loop", true); down("command + 9"); up("command + 9")
        f.check("a group at rest has no keys", seen && !shown() && fired.isEmpty, said())
        plans.rest("loop", false); down("command + 9"); up("command + 9")
        f.check("and has them again", shown() && said() == "loop.beats.4.2, loop.beats.4.2 up", said())
        fired = []
        plans.tell(["ask": "set", "command": "cue.1", "key": "F5", "how": "ask"])
        plans.tell(["ask": "set", "command": "bend.faster.2", "key": "command + b", "how": "ask"])
        down("F5"); editor.choose(.zk); up("F5")
        f.check("a key held over a template change is let go", said() == "cue.1, cue.1 up", said())
        editor.choose(.user)
        for name in [NSApplication.didResignActiveNotification, NSMenu.didBeginTrackingNotification] {
            fired = []
            down("F5"); NotificationCenter.default.post(name: name, object: nil); up("F5")
            f.check("leaving the app lets go once", said() == "cue.1, cue.1 up", said())
        }
        fired = []
        down("F5"); NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        f.check("a window that loses the keys lets go", said() == "cue.1, cue.1 up", said())
        fired = []
        up("F5"); down("command + b")
        _ = keys.handle(NSEvent.keyEvent(with: .flagsChanged, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 55)!, lib)
        f.check("letting go of Command ends a held Command key", said() == "bend.faster.2, bend.faster.2 up", said())
        fired = []
        down("F5"); down("F5"); up("F5")
        f.check("a lost key up is made good", said() == "cue.1, cue.1 up, cue.1, cue.1 up", said())
        keys.spy = nil

        let a = lib.units[0], b = lib.units[1]
        lib.choose("10"); pump()
        for (deck, id) in [(1, "1000"), (2, "1001")] { lib.load(id, to: deck) }
        f.wait(8) { a.loaded && b.loaded && a.waveReady && b.waveReady }
        for deck in [a, b] { deck.volume = 0; deck.pause() }
        for (template, play, cue, half, tag) in [(KeyTemplate.zk, ("spacebar", "n"), "a", "ctrl + shift + g", "command + t"), (.rekordbox, ("z", "n"), "a", "shift + d", ""), (.user, ("z", "n"), "F5", "shift + d", "")] {
            editor.choose(template); pump()
            press(play.0); f.check("\(template.title) plays deck 1", a.playing && !b.playing && lib.active == 1); press(play.0)
            press(play.1); f.check("\(template.title) plays deck 2", b.playing && !a.playing && lib.active == 2); press(play.1)
            a.seek(32); press(cue); let at = a.position
            down(cue); pump(0.15); let ran = a.playing; up(cue); pump()
            f.check("\(template.title) previews the cue while held", ran && !a.playing && abs(a.position - at) < 0.01, "\(ran) \(a.playing) \(a.position) \(at)")
            down("3"); pump(0.15); let hot = a.playing; editor.choose(template == .zk ? .rekordbox : .zk); up("3"); pump()
            f.check("\(template.title) lets a hot cue go after a change", hot && !a.playing && abs(a.position - 32) < 0.01, "\(hot) \(a.playing) \(a.position)")
            editor.choose(template)
            press("command + 4"); f.check("\(template.title) loops", a.loopRange != nil && a.loopBeats == 4, "\(a.loopBeats)")
            press(half); f.check("\(template.title) halves the loop", a.loopBeats == 2, "\(a.loopBeats)"); a.toggleLoop()
            if !tag.isEmpty { lib.selected = "1005"; press(tag); f.check("\(template.title) tags", lib.tagged.contains("1005")); press(tag) }
            let decks = lib.showDecks
            press("`"); f.check("\(template.title) and the decks", (lib.showDecks != decks) == (template != .zk)); press("`")
            lib.selected = "1002"; press("cursor down"); f.check("\(template.title) moves in the list", lib.selected == "1003", lib.selected ?? "")
        }
        editor.choose(.zk)
        press("v"); f.check("V plays deck 1 too", a.playing && !b.playing && lib.active == 1); press("v")
        press("shift + v"); f.check("Shift V is deck 3", !a.playing && lib.message.hasPrefix("Deck 3 is hidden"), lib.message); lib.message = ""
        for (key, id, deck, back) in [("option + cursor left", "1004", a, "1000"), ("option + cursor right", "1005", b, "1001")] {
            lib.selected = id; press(key); f.wait(8) { deck.id == id && deck.waveReady }
            f.check("\(key) loads deck \(deck.number)", deck.id == id, deck.id)
            lib.load(back, to: deck.number); f.wait(8) { deck.id == back && deck.waveReady }
            deck.volume = 0; deck.pause()
        }
        lib.setCount(4)
        let c3 = lib.units[2], c4 = lib.units[3]
        for (key, id, deck) in [("shift + cursor left", "1002", c3), ("shift + cursor right", "1003", c4)] {
            lib.selected = id; press(key)
            f.wait(8) { deck.loaded && deck.waveReady }
            deck.volume = 0; deck.pause()
            f.check("\(key) loads deck \(deck.number)", deck.id == id && a.id == "1000" && b.id == "1001", deck.id)
        }
        press("shift + spacebar"); f.check("Shift Space plays deck 3 alone", c3.playing && !a.playing && !b.playing && !c4.playing && lib.active == 3); press("shift + spacebar")
        press("shift + n"); f.check("Shift N plays deck 4 alone", c4.playing && !a.playing && !b.playing && !c3.playing && lib.active == 4); press("shift + n")
        for (deck, cue, first, back, on, before, after) in [(c3, "shift + a", "shift + 1", "shift + s", "shift + f", "shift + w", "shift + r"), (c4, "shift + ;", "shift + 6", "shift + j", "shift + l", "shift + u", "shift + o")] {
            let others = [a, b].map(\.position)
            deck.seek(32); press(cue); let at = deck.position
            down(cue); pump(0.15); let ran = deck.playing; up(cue); pump()
            f.check("deck \(deck.number): \(cue) previews the cue", ran && !deck.playing && abs(deck.position - at) < 0.01, "\(ran) \(deck.position) \(at)")
            if let hot = deck.hot["A"] { deck.seek(40); down(first); pump(0.15); let near = deck.position; up(first); pump(); f.check("deck \(deck.number): \(first) is hot cue A", (0...1).contains(near - hot), "\(near) \(hot)") }
            deck.seek(40); let bar = BeatJump.far * 60 / deck.bpm
            press(on); let far = deck.position; press(back)
            f.check("deck \(deck.number): jumps", abs(far - 40 - bar) < 0.05 && abs(deck.position - 40) < 0.05, "\(far) \(deck.position) \(bar)")
            deck.seek(20); press(after); let next = deck.position; deck.seek(60); press(before)
            f.check("deck \(deck.number): memory cues", next > 20 && deck.memory.contains { abs($0 - next) < 0.01 } && deck.position < 60, "\(next) \(deck.position)")
            f.check("deck \(deck.number): decks 1 and 2 stay", [a, b].map(\.position) == others)
        }
        a.seek(40); press("ctrl + shift + s"); f.check("⌃ has the small jump of deck 1", abs(40 - a.position - BeatJump.near * 60 / a.bpm) < 0.05, "\(a.position)")
        lib.setCount(2)
        let third = c3.position
        press("shift + spacebar"); press("shift + s"); f.check("with two decks the keys of deck 3 only say why", !c3.playing && c3.position == third && lib.active < 3 && lib.message.hasPrefix("Deck 3 is hidden"), lib.message)
        lib.message = ""
        for key in [GridStage.key, NoteLesson.key] { UserDefaults.standard.set(true, forKey: key) }
        func cues(_ deck: Deck, _ hot: [String: Double]) { deck.applyBrowserLayout(CuePlan(bpm: deck.bpm, first: deck.first, hot: hot, memory: deck.memory, pinkHot: [], pinkMemory: [])) }
        let owned = (a.hot, b.hot)
        cues(a, ["A": 10, "B": 26, "C": 42, "F": 80])
        for (at, letter) in [(0.0, "A"), (17.9, "A"), (18.1, "B"), (26, "B"), (41, "C"), (60, "C"), (62, "F"), (110, "F")] {
            a.seek(at); press("x"); f.check("X at \(at) s opens \(letter)", a.editingPad == letter, "\(a.editingPad ?? "-")"); press("x")
        }
        a.seek(18); press("x"); f.check("a tie opens the earlier cue", a.editingPad == "A", "\(a.editingPad ?? "-")")
        a.seek(42); press("x"); f.check("the key closes the panel although another cue is nearer now", a.editingPad == nil)
        cues(a, ["C": 20, "A": 40]); a.seek(30); press("x"); f.check("also when the letters run backwards", a.editingPad == "C"); press("x")
        cues(a, [:]); a.seek(33); press("x"); f.check("without hot cues the empty panel of A opens", a.editingPad == "A" && a.hot.isEmpty); press("x")
        cues(a, ["B": 26, "C": 42]); cues(b, ["C": 32, "E": 64]); a.seek(26); b.seek(70)
        press("x"); f.check("X opens it on deck 1", a.editingPad == "B" && b.editingPad == nil && lib.active == 1)
        press(","); f.check("comma opens it on deck 2 and closes the other", b.editingPad == "E" && a.editingPad == nil && lib.active == 2)
        press("x"); f.check("and back again", a.editingPad == "B" && b.editingPad == nil && lib.active == 1); press(",")
        cues(a, owned.0); cues(b, owned.1)
        press("."); f.check("period opens the memory cues of deck 2", b.showMemory && b.editingPad == nil)
        let panel = BoardWindow(contentRect: NSRect(x: -30000, y: -30000, width: 200, height: 200), styleMask: .borderless, backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        window.addChildWindow(panel, ordered: .above)
        func inside(_ text: String) -> Bool { let took = keys.handle(event(.keyDown, text, in: panel), lib); _ = keys.handle(event(.keyUp, text, in: panel), lib); pump(0.06); return took }
        f.check("the key closes its panel from inside", inside(".") && !b.showMemory)
        f.check("a panel of something else keeps its keys", !inside("z") && !a.showMemory)
        press("z"); let spot = a.first
        a.seek(32.06); f.check("deck keys go on in an open panel", inside("e") && a.showMemory && abs(((a.hot["C"] ?? 0) - 32.06)) < 0.002 && a.first != spot, "\(a.hot) \(a.first)"); a.undo()
        f.check("the list keys do not", !inside("return") && !inside("cursor down"))
        press("z"); f.check("Z closes it", !a.showMemory)
        a.showPads = false; press("x"); f.check("hidden pads come back for the panel", a.showPads && a.editingPad == "C"); press("x")
        UserDefaults.standard.removeObject(forKey: GridStage.key)
        a.seek(32.06); let still = (a.first, a.hot)
        press("x"); GridStage.shared.start(1)
        f.check("in the guide E only shows it", inside("e") && a.first == still.0 && a.hot == still.1); GridStage.shared.close(); press("x"); NoteLesson.shared.end(away: true)
        press("e"); f.check("after it E sets the beat", a.first != still.0); a.undo()
        lib.showDecks = false; press("x"); f.check("no panel without decks", a.editingPad == nil); lib.showDecks = true
        window.removeChildWindow(panel)
        lib.setCount(4); press("shift + x"); f.check("Shift X is deck 3", c3.editingPad == "C" && lib.active == 3)
        lib.setCount(2); f.check("a panel leaves with its deck", c3.editingPad == nil)
        f.check("ZK keeps D and K silent", { editor.choose(.zk); let was = a.memory, side = lib.active; let took = down("d") && down("k"); up("d"); up("k"); return took && a.memory == was && lib.active == side }())
        editor.choose(.rekordbox)
        a.seek(20); press("t"); f.check("REKORDBOX calls the next memory cue", a.position == 32, "\(a.position)")
        a.seek(20); press("command + t"); f.check("REKORDBOX skips 5 seconds", abs(a.position - 25) < 0.01, "\(a.position)")
        a.seek(40.2); let memories = a.memory.count
        press("shift + t"); f.check("REKORDBOX sets a memory cue", a.memory.count == memories + 1, "\(a.memory)"); a.undo()
        press("shift + 5"); let lock = a.keyLock; press("shift + 5"); f.check("REKORDBOX has Master Tempo", a.keyLock != lock)

        plans.arrange(KeyboardLayout.types("com.apple.keylayout.Norwegian"))
        f.check("Norwegian names", plans.name(41) == ";" && plans.cap(";") == "Ø" && plans.cap("'") == "Æ" && plans.cap("[") == "Å" && plans.name(27) == "=" && plans.cap("=") == "+" && plans.name(44) == "-", "\(plans.name(41)) \(plans.cap(";")) \(plans.name(27)) \(plans.name(44))")
        f.check("Ø is Loop out on deck 2", plans.mark("loop", 2) == "Ø" && plans.uses[KeyboardPlan.slot(";", [])]?.id == "310c")
        keys.spy = { fired.append(($0, $1)) }
        for template in KeyTemplate.allCases { editor.choose(template); every("Norwegian " + template.title) }
        lib.setCount(4); editor.choose(.zk); every("Norwegian, four decks")
        f.check("Ø with Shift is cue on deck 4", plans.mark("cue", 4) == "⇧Ø", plans.mark("cue", 4))
        lib.setCount(2)
        keys.spy = nil
        editor.choose(.rekordbox)
        let nordic = Stand(ShortcutGuide(step: 0).padding(24).frame(width: 696).background(.black).preferredColorScheme(.dark).buttonStyle(.plain), NSSize(width: 696, height: 640))
        nordic.shot(out, "norwegian")
        plans.arrange(KeyboardLayout.types("com.apple.keylayout.German"))
        f.check("German Y and Z trade places", plans.name(6) == "y" && plans.name(16) == "z" && KeyboardPlan.row(3, 0).first { $0 != "`" } == "y")
        plans.arrange(map)

        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { event in
            nonisolated(unsafe) let key = event
            return MainActor.assumeIsolated { keys.handle(key, lib) } ? nil : event
        }
        plans.open(f.folder.appendingPathComponent("second.json"))
        lib.panel = .settings; pump(0.4)
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize), pane = d.rig.window
        func type(_ text: String, again: Bool = false) {
            for kind in [NSEvent.EventType.keyDown, .keyUp] { app.postEvent(event(kind, text, again: again && kind == .keyDown, in: pane), atStart: false) }
            let end = Date().addingTimeInterval(0.35)
            while Date() < end {
                if let next = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { app.sendEvent(next) }
                d.rig.root.layoutSubtreeIfNeeded(); CATransaction.flush()
            }
        }
        func escape() { type("escape") }
        func bound(_ name: String) -> [String] { plans.keys(plans.at(name)!) }
        d.open(.shortcuts, wait: 0.6)
        func pose(_ name: String) { d.pump(0.5); d.shot(out, name) }
        f.check("Settings show ZK", d.find("Shortcuts ZK SPLIT") != nil && d.find("More") == nil)
        let half = d.cut().filter { !$0.contains("TextField") }
        f.check("nothing but the filter field at the fold", half.isEmpty, half.joined(separator: ", "))
        pose("settings-zk")
        f.check("the keys of decks 3 and 4 are listed", ShortcutTables.upper.count == 19 && ShortcutTables.upper.allSatisfy { !$0.keys.contains(nil) }, ShortcutTables.upper.map(\.label).joined(separator: ", "))
        lib.setCount(4); d.pump(0.4)
        d.press("Shift", wait: 0.4)
        pose("four-shift")
        d.press("Control", wait: 0.4)
        pose("four-tools")
        d.press("Control", wait: 0.2)
        d.press("Shift", wait: 0.4)
        pose("four")
        d.scroll(660); d.pump(0.3); pose("four-table"); d.scroll(1200); d.pump(0.3); pose("four-lower"); d.scroll(0)
        lib.setCount(2); d.pump(0.4)
        type("g")
        f.check("a key only shows itself", !a.playing && plans.template == .zk && !editor.busy)
        d.press("Play or pause", wait: 0.3)
        f.check("a fixed template offers USER", editor.busy && !editor.listening && d.find("Change in USER") != nil && d.find("Copy all to USER") != nil)
        pose("settings-fixed")
        escape()
        f.check("Escape closes the offer first", !editor.busy && lib.panel == .settings)
        d.press("Shortcuts REKORDBOX"); f.check("REKORDBOX at once", plans.template == .rekordbox && plans.mark("play", 1) == "Z")
        pose("settings-rekordbox")
        d.press("Loop on or off · Reloop"); d.press("Change in USER", wait: 0.4)
        f.check("the offer goes on in USER", plans.template == .user && editor.listening && editor.pick?.key == "g", "\(String(describing: editor.pick))")
        pose("capture")
        let row = RowSize.height, size = lib.units[0].position
        type("command + +"); f.check("a taken key asks", editor.owner == plans.at("rows.larger") && RowSize.height == row && bound("loop.1") == ["g"], "\(editor.owner.map { plans.commands[$0].name } ?? "none")")
        type("shift + g"); f.check("another key can be pressed instead", editor.owner == plans.at("loop.double.1") && d.find("Swap") != nil)
        pose("conflict")
        d.press("Swap"); f.check("swap", bound("loop.1") == ["shift + g"] && bound("loop.double.1") == ["g"] && !editor.busy)
        pose("swapped")
        type("command + z"); f.check("Command Z undoes", bound("loop.1") == ["g"] && bound("loop.double.1") == ["shift + g"])
        for text in ["command + q", "command + w", "command + h", "command + ,", "command + z", "tab"] {
            d.press("Loop on or off · Reloop"); type(text)
            f.check("\(text) is refused with a reason", editor.listening && !editor.problem.isEmpty && bound("loop.1") == ["g"] && lib.panel == .settings, editor.problem)
            if text == "command + q" { pose("refused") }
            escape()
            f.check("Escape stops listening only", !editor.busy && lib.panel == .settings)
        }
        d.press("Loop on or off · Reloop"); d.press("Add key"); type("F6")
        f.check("two keys for one function", bound("loop.1") == ["g", "F6"], "\(bound("loop.1"))")
        d.press("Loop on or off · Reloop"); type("x"); f.check("a new key", bound("loop.1") == ["x", "F6"], "\(bound("loop.1"))")
        d.press("Loop on or off · Reloop"); f.check("Reset is there", d.find("Reset") != nil); d.press("Reset"); f.check("reset one", bound("loop.1") == ["g"])
        d.press("Loop on or off · Reloop"); d.press("Remove"); f.check("remove one", bound("loop.1").isEmpty && plans.uses[KeyboardPlan.slot("g", [])] == nil && !editor.busy)
        d.press("G"); f.check("an empty key offers functions", editor.busy && !editor.listening && d.find("Choose function") != nil)
        pose("empty")
        editor.assign(plans.at("quantize.1")!); d.pump(0.2)
        f.check("a function for an empty key", plans.uses[KeyboardPlan.slot("g", [])]?.deck == 1 && !editor.busy)
        editor.undo(); editor.undo()
        f.check("undo goes back step by step", bound("loop.1") == ["g"])
        d.scroll(660); d.pump(0.3)
        editor.pick(plans.at("memory.set.2")!, "shift + p", map: false); d.pump(0.4)
        d.shot(out, "table")
        type("shift + 9"); f.check("changed in the table", bound("memory.set.2") == ["shift + 9"], "\(bound("memory.set.2"))")
        editor.pick(plans.at("quantize.2")!, nil, map: false); type("option + z"); f.check("a function without a key gets one", bound("quantize.2") == ["option + z"])
        d.scroll(0)
        let kept = plans.state.keys
        lib.panel = nil; pump()
        plans.open(f.folder.appendingPathComponent("second.json"))
        f.check("all of it is there after a restart", plans.template == .user && plans.state.keys == kept && !plans.state.undo)
        editor.choose(.zk); editor.choose(.user); f.check("and after a look at ZK", plans.state.keys == kept)
        f.check("position never moved while editing", lib.units[0].position == size)
        try Data("{\"schema\":1,\"us".utf8).write(to: f.folder.appendingPathComponent("second.json"))
        plans.open(f.folder.appendingPathComponent("second.json"))
        let left = try FileManager.default.contentsOfDirectory(atPath: f.folder.path).filter { $0.hasPrefix("second.damaged-") }
        f.check("a damaged file is kept and ZK is used", plans.template == .zk && left.count == 1 && plans.state.note.contains("kept"), "\(left) \(plans.state.note)")
        pose("damaged")
        plans.open(f.folder.appendingPathComponent("third.json"))

        lib.panel = .keyboard; pump(0.2)
        for template in KeyTemplate.allCases {
            editor.choose(template)
            let guide = StudioSheet(lib: lib, panel: .keyboard).environmentObject(StudioTiming())
            let g = Stand(guide, NSHostingView(rootView: guide).fittingSize)
            g.pump(0.6)
            f.check("the guide shows \(template.title)", g.find("Shortcuts " + template.title) != nil && ShortcutStep.all.count == 5)
            g.shot(out, "guide-" + template.rawValue)
            print("    ", ShortcutStep.all.map(\.text).joined(separator: " | "))
        }
        lib.panel = nil
        for (command, key) in [("load.previous.2", "command + 8"), ("memory.previous.2", "command + 9"), ("settings", "command + ,")] where !plans.commands[plans.at(command)!].fixed {
            plans.tell(["ask": "set", "command": command, "key": key, "how": "replace"])
        }
        let tight = ScrollView { VStack(alignment: .leading, spacing: 16) { ShortcutPicker(); ShortcutGuide(step: 3); ShortcutTables(filter: "") }.padding(.horizontal, 28).padding(.vertical, 20) }
        let small = Stand(tight.frame(width: 704, height: 440).background(.black).preferredColorScheme(.dark).buttonStyle(.plain).environmentObject(StudioTiming()), NSSize(width: 704, height: 440))
        editor.pick(plans.at("loop.beats.half.2")!, "command + 6", map: true); small.pump(0.4)
        small.shot(out, "small")
        type("command + a")
        small.pump(0.4)
        small.shot(out, "small-conflict")
        editor.cancel()

        let many = 200
        var c = cpu()
        for n in 0..<many { editor.choose(n % 2 == 0 ? .zk : .rekordbox) }
        print(String(format: "a template change %.2f ms, saved to disk", Double(cpu() - c) / 1e6 / Double(many)))
        keys.spy = { _, _ in }
        c = cpu()
        for _ in 0..<5000 { down("shift + g"); up("shift + g") }
        print(String(format: "a key press %.1f µs", Double(cpu() - c) / 1e3 / 5000))
        keys.spy = nil
        f.check("the app's own data is untouched", (try? Data(contentsOf: real)) == untouched)
        f.finish()
    }
}
