import AppKit
import SwiftUI
import StudioKit

@MainActor private var home: NSWindow?
private final class HoldApp: NSApplication {
    override var mainWindow: NSWindow? { MainActor.assumeIsolated { home } }
    override var keyWindow: NSWindow? { MainActor.assumeIsolated { home } }
}
private final class HoldWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}
private final class HoldHost<T: View>: NSHostingView<T> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

@main struct Hold {
    @MainActor static func main() throws {
        precondition(CommandLine.arguments.contains("--preview"))
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = HoldApp.shared
        app.setActivationPolicy(.prohibited)
        let f = try Fixture(32), saved = UserDefaults.standard
        let art = f.folder.appendingPathComponent("tile.png")
        let tile = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 32, pixelsHigh: 32, bitsPerSample: 8, samplesPerPixel: 3, hasAlpha: false, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        memset(tile.bitmapData!, 150, tile.bytesPerRow * 32)
        try tile.representation(using: .png, properties: [:])!.write(to: art)
        f.change("1001", ["artwork": art.path])
        try f.write()
        let lib = try f.library(), keys = SplitKeys(), plans = KeyboardPlans.shared
        lib.choose("all")
        lib.setCount(4)
        plans.tell(["ask": "open", "zk": studioURL("Profiles/Keyboard/ZK_Split_Qwerty.mappings").path, "rekordbox": studioURL("Profiles/Keyboard/rekordbox.json").path, "file": f.folder.appendingPathComponent("keyboard.json").path])
        plans.arrange(KeyboardLayout.types("com.apple.keylayout.US"))
        ShortcutEditor.shared.start(.zk)
        for n in 1...4 {
            for (command, key) in [("eject", "F\(n)"), ("load", "F\(n + 4)")] {
                plans.tell(["ask": "set", "command": "\(command).\(n)", "key": key, "how": "replace"])
                f.check("\(command) key for deck \(n)", plans.command(KeyStroke(key)) == plans.at("\(command).\(n)"))
            }
        }
        let center = MidiCenter.shared
        center.open(lib)
        let size = NSSize(width: 1500, height: DeckSizes(4, .full).height)
        let window = HoldWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless, backing: .buffered, defer: false)
        let panel = DeckPanel(decks: lib.visible, active: Binding(get: { lib.active }, set: { lib.active = $0 }), onTrackDrop: { lib.load($0, to: $1) }, onEject: { lib.eject($0) })
        let host = HoldHost(rootView: panel.environment(\.trackMenu, lib))
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        home = window
        _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        func pump(_ seconds: Double = 0.08) {
            let end = Date().addingTimeInterval(seconds)
            while Date() < end {
                if let event = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.003), inMode: .default, dequeue: true) { app.sendEvent(event) }
                host.layoutSubtreeIfNeeded()
                CATransaction.flush()
            }
        }
        func key(_ text: String) {
            let stroke = KeyStroke(text)
            for kind in [NSEvent.EventType.keyDown, .keyUp] {
                let event = NSEvent.keyEvent(with: kind, location: .zero, modifierFlags: stroke.flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: plans.codes[stroke.key]!)!
                if !keys.handle(event, lib) { f.check("key handled \(text)", false) }
            }
        }
        func midi(_ name: String, _ n: Int = 0) {
            let command = center.commands.firstIndex { $0.name == name }!
            [MidiAct(time: mach_absolute_time(), value: 1, command: UInt16(command), deck: UInt8(n), gesture: MidiAct.press)].withUnsafeBufferPointer(center.hands!.run)
        }
        func menu(_ id: String, _ name: String) {
            let item = TrackMenu(lib: lib, song: lib.tracks[id]!, ids: [id]).build().item(withTitle: name)
            guard let item, let action = item.action, app.sendAction(action, to: item.target, from: item) else { return f.check("menu \(name)", false) }
        }
        var number = 0
        func click(_ label: String, badge: Bool) {
            pump()
            func find(_ element: NSObject, _ depth: Int) -> NSAccessibilityElementProtocol? {
                guard depth < 80 else { return nil }
                func read(_ key: String) -> Any? {
                    let selector = NSSelectorFromString(key)
                    return element.responds(to: selector) ? element.perform(selector)?.takeUnretainedValue() : nil
                }
                if read("accessibilityLabel") as? String == label || read("accessibilityTitle") as? String == label { return element as? NSAccessibilityElementProtocol }
                for child in read("accessibilityChildren") as? [NSObject] ?? [] {
                    if let found = find(child, depth + 1) { return found }
                }
                return nil
            }
            guard let button = find(host, 0) else { return f.check("find \(label)", false) }
            let rect = window.convertFromScreen(button.accessibilityFrame())
            let point = badge ? NSPoint(x: rect.minX + 7, y: rect.maxY - 7) : NSPoint(x: rect.midX, y: rect.midY)
            number += 1
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                app.postEvent(NSEvent.mouseEvent(with: kind, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: number, clickCount: 1, pressure: kind == .leftMouseUp ? 0 : 1)!, atStart: false)
            }
            pump()
        }
        let recorder = Recorder.shared
        Recorder.folder = f.folder
        recorder.kept = nil
        recorder.start()
        let lock = "studio.protectPlaying"
        f.check("Load lock starts off", !saved.bool(forKey: lock))
        pump(0.4)
        for d in lib.visible {
            let n = d.number, other = lib.units[n % 4]
            let ejectNote = "Pause deck \(n) to eject it.", undoNote = "Pause deck \(n) to undo the load."
            func check(_ name: String, _ ok: Bool) { f.check("deck \(n) \(name)", ok, "\(d.id) \(d.playing) \(lib.message)") }
            func load(_ id: String, playing: Bool = false) {
                d.pause()
                lib.load(id, to: n)
                lib.message = ""
                if playing { d.seek(20); d.playPause() }
            }
            lib.load("1010", to: other.number)
            other.playPause()
            let reference = other.player?.reel
            for locked in [false, true] {
                saved.set(locked, forKey: lock)
                for path in ["cover", "badge", "number", "key", "MIDI", "deck"] {
                    let id = path == "number" ? "1002" : "1001"
                    load(id, playing: true)
                    let reel = d.player?.reel
                    func eject(_ playing: Bool) {
                        switch path {
                        case "key": key("F\(n)")
                        case "MIDI": midi("eject", n)
                        case "deck": d.eject()
                        default: click(playing ? ejectNote : "Eject deck \(n)", badge: path == "badge")
                        }
                    }
                    eject(true)
                    check("\(path) playing, lock \(locked)", d.id == id && d.playing && d.player?.reel === reel && (path == "deck" || lib.message == ejectNote))
                    if path == "cover" { check("cover present", TrackArt.cached(d.path, d.artwork, width: 160, override: nil) != nil) }
                    d.pause()
                    eject(false)
                    check("\(path) paused, lock \(locked)", d.id.isEmpty && !d.playing)
                    if path != "deck" {
                        key("command + z")
                        check("undo paused eject by \(path)", d.id == id && !d.playing)
                    }
                }
                load("1000")
                lib.addTags(["1023"])
                lib.clearTags()
                lib.patchInfo(id: "1020") { $0.rating = 3 }
                let plan = CuePlan(bpm: 120, first: 0, hot: ["C": 32, "D": 64], memory: [0, 32], pinkHot: [], pinkMemory: [])
                lib.applyCues([("1021", plan)], action: "Suggested cues")
                load("1001", playing: true)
                let depth = lib.undoDepth
                key("command + z")
                check("latest load blocks older edits", d.id == "1001" && d.playing && depth == 3 && lib.undoDepth == depth && lib.tagList.isEmpty && lib.tracks["1020"]?.rating == 3 && lib.tracks["1021"]?.hot["D"] == 64 && lib.message == undoNote)
                lib.patchInfo(id: "1020") { $0.rating = 4 }
                key("command + z")
                check("a newer rating still undoes", d.playing && lib.tracks["1020"]?.rating == 3 && lib.undoDepth == depth)
                let memories = d.memory
                d.addMemory()
                let edited = d.memory != memories
                key("command + z")
                check("a newer cue still undoes", edited && d.playing && d.memory == memories && lib.undoDepth == depth)
                lib.message = ""
                midi("undo")
                check("MIDI undo keeps the step", d.playing && d.id == "1001" && lib.message == undoNote && lib.undoDepth == depth)
                d.pause()
                key("command + z")
                check("pause and retry", d.id == "1000" && lib.tracks["1021"]?.hot["D"] == 64)
                key("command + z")
                check("older cue follows", lib.tracks["1021"]?.hot["D"] == nil && lib.tracks["1020"]?.rating == 3)
                key("command + z")
                check("older rating follows", lib.tracks["1020"]?.rating == 0 && lib.tagList.isEmpty && lib.undoDepth == 1)
                key("command + z")
                check("older Tag List follows", lib.tagList == ["1023"] && lib.undoDepth == 0)
                d.playPause()
                lib.message = ""
                key("command + z")
                check("previous track stays put", d.playing && d.id == "1000" && lib.message == undoNote)
                d.pause()
                midi("undo")
                check("previous track after pause", d.id == "1001" && !d.playing)
                d.seek(d.cueTimes.value)
                d.cueDown()
                check("held Cue is a preview", d.held != nil && d.canUnload)
                key("command + z")
                check("undo under held Cue", d.id == "1000" && !d.playing)
                d.trigger("C")
                check("held pad ejects", d.held != nil && lib.eject(n) && d.id.isEmpty)
                load("1002", playing: true)
                lib.selected = "1003"
                key("return")
                check("Return honors Load lock", d.id == (locked ? "1002" : "1003") && d.playing == locked)
            }
            saved.set(false, forKey: lock)
            for mode in ["slip", "slip pad", "reverse", "slip reverse", "loop", "fader", "latched"] {
                load("1000")
                load("1001", playing: mode != "latched")
                switch mode {
                case "slip": d.toggleSlip(); d.playPause()
                case "slip pad": d.toggleSlip(); d.trigger("C")
                case "reverse": d.toggleReverse()
                case "slip reverse": d.slipReverse(true)
                case "loop": d.toggleLoop()
                case "fader": d.volume = 0
                default: d.cueDown(); d.playPause(); d.cueUp()
                }
                let started = d.silent.rests || d.silent.pad != nil || d.reversal != .off || d.loopRange != nil || d.volume == 0 || mode == "latched" && d.held == nil
                let rejected = !lib.eject(n) && lib.message == ejectNote
                key("command + z")
                check("\(mode) keeps playing", started && rejected && d.playing && d.id == "1001" && lib.message == undoNote)
                d.volume = 1
            }
            for action in ["load key", "MIDI", "menu", "previous", "drop", "double"] {
                load("1002", playing: true)
                lib.selected = "1003"
                switch action {
                case "load key": key("F\(n + 4)")
                case "MIDI": midi("load", n)
                case "menu": menu("1003", "Load on deck \(n)")
                case "previous": midi("load.previous", n)
                case "drop": if let id = DeckDropTarget.identifier([DeckDropTarget.prefix + "1003"]) { _ = panel.onTrackDrop?(id, n) }
                default: other.setMaster(); midi("double", n)
                }
                check("deliberate \(action)", d.id == (action == "double" ? other.id : action == "previous" ? lib.selected : "1003") && d.id != "1002")
            }
            load("1004", playing: true)
            menu("1004", "Remove from collection…")
            check("menu keeps playing track", d.playing && d.id == "1004" && lib.panel == nil && lib.message.contains("Pause"))
            d.pause()
            menu("1004", "Remove from collection…")
            check("paused menu asks before removing", lib.panel == .remove)
            lib.panel = nil
            d.playPause()
            lib.removeSongs(["1004"])
            check("confirmation rechecks playback", d.playing && d.id == "1004" && lib.tracks["1004"] != nil && lib.message.contains("Pause"))
            d.pause()
            lib.removeSongs(["1004"])
            check("confirmed removal ejects paused track", d.id.isEmpty && lib.tracks["1004"] == nil)
            key("command + z")
            check("undo restores the library row", lib.tracks["1004"] != nil)
            let imported = "200\(n)", file = f.folder.appendingPathComponent(imported + ".wav")
            try FileManager.default.copyItem(at: f.folder.appendingPathComponent("one.wav"), to: file)
            var song = f.track(imported, n)
            song["path"] = file.path
            let step: UInt64 = try lib.added.ask(["do": "drop", "songs": [["song": song]]])
            lib.relayer()
            load(imported, playing: true)
            lib.pushAdded(step)
            key("command + z")
            check("undo import cannot empty a playing deck", d.playing && d.id == imported && lib.tracks[imported] != nil && lib.undoDepth == 1 && lib.message.contains("Pause"))
            d.pause()
            key("command + z")
            check("undo import after pause", d.id.isEmpty && lib.tracks[imported] == nil && lib.undoDepth == 0)
            check("recording and the other deck continue", recorder.running && other.id == "1010" && other.playing && other.player?.reel === reference)
            other.pause()
        }
        lib.load("1000", to: 1)
        let full = lib.current
        for i in 0..<64 { lib.patchInfo(id: "1022") { $0.rating = 2 + i % 2 } }
        lib.load("1001", to: 1)
        full.playPause()
        lib.patchInfo(id: "1022") { $0.rating = 5 }
        key("command + z")
        f.check("new edit at the undo limit", lib.tracks["1022"]?.rating == 3 && lib.undoDepth == 63)
        key("command + z")
        f.check("the load still comes next", full.playing && full.id == "1001" && lib.undoDepth == 63 && lib.message.contains("Pause deck 1"))
        let at = full.position
        f.wait(5) { lib.message.isEmpty }
        f.check("the note clears during playback", lib.message.isEmpty && full.playing && full.position > at + 2)
        full.pause()
        recorder.finish()
        f.check("the recording has audio", recorder.result.map { $0.seconds > 0 && $0.peak > -100 && $0.lost == 0 && $0.cause == 0 } == true, String(describing: recorder.result))
        window.orderOut(nil)
        f.finish()
    }
}
