import AppKit
import Foundation

enum BeatJump {
    static let key="studio.beatJump",choices=[2,4,8,16],usual=8
    static var bars:Int {
        let saved=UserDefaults.standard.integer(forKey:key)
        return choices.contains(saved) ? saved:usual
    }
    static var far:Double {Double(bars*4)}
    static var near:Double {Double(bars)/2}
    static func small(_ bars:Int)->String {bars==2 ? "1 beat":"\(bars/2) beats"}
    static func words(_ code:String)->(short:String,long:String,label:String)? {
        guard let forward=["9d":true,"a4":false,"9a":true,"a1":false][code] else{return nil}
        let size=["9d","a4"].contains(code) ? "\(bars) bars":small(bars)
        return ((forward ? "+":"−")+size,size+(forward ? " forward":" back"),(forward ? "Forward ":"Backward ")+size)
    }
}

@MainActor final class SplitKeys {
    struct Entry { let id: String, label: String, key: String }
    static var shown: [Entry] { KeyboardPlans.shared.entries }
    var list: [Entry] { Self.shown }
    private let plans = KeyboardPlans.shared
    private var hands: MidiCommands?
    private weak var lib: Library?
    private weak var window: NSWindow?
    private var down = [UInt16: (command: Int, flags: NSEvent.ModifierFlags)]()
    private var watch = [NSObjectProtocol]()
    #if STUDIO_PLAYER_TESTS
    var spy: ((Int, Bool) -> Void)?
    #endif

    init() {
        watch = [NSApplication.didResignActiveNotification, NSMenu.didBeginTrackingNotification, NSWindow.didResignKeyNotification].map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
                let window = note.object as? NSWindow
                MainActor.assumeIsolated { if let self, window == nil || window === self.window { self.release { _ in true } } }
            }
        }
    }
    deinit { watch.forEach(NotificationCenter.default.removeObserver) }

    @discardableResult private func release(_ which: (NSEvent.ModifierFlags) -> Bool) -> Bool {
        let keys = down.filter { which($0.value.flags) }.keys
        for key in keys { letGo(key) }
        return !keys.isEmpty
    }
    @discardableResult private func letGo(_ key: UInt16) -> Bool {
        guard let (command, _) = down.removeValue(forKey: key) else { return false }
        run(command, false)
        return true
    }
    private func run(_ command: Int, _ down: Bool) {
        #if STUDIO_PLAYER_TESTS
        if let spy { spy(command, down); return }
        #endif
        let one = plans.commands[command]
        if one.act == "grid.set", GridStage.shared.open {
            if down { GridStage.shared.press(one.deck) }
            return
        }
        if down, !one.apart, let lib {
            guard one.deck <= lib.count else { return lib.hint("Deck \(one.deck) is hidden. Show 4 decks to use it.") }
            lib.active = one.deck
        }
        hands?.key(command, one.deck, down: down)
    }
    private func press(_ command: Int, _ m: Library) {
        if hands == nil || lib !== m {
            lib = m
            hands = MidiCommands(m, plans.commands.map(\.act), KeyCommands.hands)
        }
        run(command, true)
    }

    func handle(_ e: NSEvent, _ m: Library) -> Bool {
        if IntroGate.shared.story != nil { return false }
        if e.type == .flagsChanged {
            if !e.modifierFlags.contains(.command) { release { $0.contains(.command) } }
            return false
        }
        if e.type == .keyUp { return letGo(e.keyCode) }
        guard !ShortcutEditor.shared.listening, let stroke = plans.stroke(e) else { return false }
        let flags = stroke.flags, found = plans.command(stroke), command = found.map { plans.commands[$0] }
        if let found, command?.anywhere == true, flags.contains(.command), let home = e.window?.sheetParent ?? e.window, home === NSApp.mainWindow,
           m.panel == .settings || m.panel == nil && home.attachedSheet == nil {
            if !e.isARepeat { press(found, m) }
            return true
        }
        if AboutGate.shared.holds(e), !AboutGate.shared.gives(e, command?.name) { return true }
        guard m.panel == nil, let window = e.window, window.isKeyWindow else { return false }
        if window !== NSApp.mainWindow { return panel(e, m, window, found) }
        guard window.attachedSheet == nil else { return false }
        if let found, command?.name == "settings" { press(found, m); return true }
        if window.firstResponder is NSTextView { return false }
        if stroke == KeyStroke([], "spacebar"), m.past.tape.space(e.isARepeat) { return true }
        guard let found, let command else { return stroke.key.count == 1 && flags.isDisjoint(with: [.command, .control]) }
        if e.isARepeat {
            if command.repeats, down[e.keyCode]?.command == found { press(found, m) }
            return true
        }
        hold(e, found, m, window)
        return true
    }
    private func hold(_ e: NSEvent, _ command: Int, _ m: Library, _ window: NSWindow) {
        letGo(e.keyCode)
        self.window = window
        down[e.keyCode] = (command, e.modifierFlags.intersection(KeyStroke.all))
        press(command, m)
    }
    private func panel(_ e: NSEvent, _ m: Library, _ window: NSWindow, _ found: Int?) -> Bool {
        guard let found, !plans.commands[found].apart, CuePanels.open(m), let home = NSApp.mainWindow, window.parent === home, home.attachedSheet == nil,
              !(window.firstResponder is NSTextView), !NSApp.isFullKeyboardAccessEnabled || plans.stroke(e)?.key != "spacebar" else { return false }
        if !e.isARepeat { hold(e, found, m, window) } else if plans.commands[found].repeats, down[e.keyCode]?.command == found { press(found, m) }
        return true
    }
}

@MainActor enum CuePanels {
    enum Kind { case memory, cue }

    static func open(_ m: Library) -> Bool { m.visible.contains { $0.editingPad != nil || $0.showMemory } }
    static func toggle(_ m: Library, _ deck: Deck, _ kind: Kind) {
        guard deck.loaded, m.showDecks else { return }
        let shut = kind == .memory ? deck.showMemory : deck.editingPad != nil
        NoteLesson.shared.end(away: true)
        for other in m.units {
            if other.showMemory { other.showMemory = false }
            if other.editingPad != nil { other.editingPad = nil }
        }
        if shut { return }
        switch kind {
        case .memory: deck.showMemory = true
        case .cue: deck.edit(pad: deck.nearestPad)
        }
    }
}
