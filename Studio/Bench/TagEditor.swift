import AppKit
import StudioKit
import SwiftUI

final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { self === front }
    override var isMainWindow: Bool { self === front }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}
@MainActor var front: NSWindow?

extension NSWindow {
    @objc func benchOrder(_ mode: NSWindow.OrderingMode, relativeTo other: Int) { benchAlpha(0); benchOrder(mode, relativeTo: other) }
    @objc func benchAlpha(_ value: CGFloat) { benchAlpha(0) }
}
extension NSApplication {
    @objc func benchKeyWindow() -> NSWindow? { front }
    @objc func benchActive() -> Bool { true }
}
func swap(_ type: AnyClass, _ a: Selector, _ b: Selector) {
    guard let x = class_getInstanceMethod(type, a), let y = class_getInstanceMethod(type, b) else { fatalError("no \(a)") }
    method_exchangeImplementations(x, y)
}

@MainActor final class Desk {
    let window: KeyWindow, host: NSView, out: String
    private var number = 0

    init(_ view: some View, _ out: String, _ size: NSSize? = nil) {
        let host = NSHostingView(rootView: AnyView(view))
        host.safeAreaRegions = []
        (self.host, self.out) = (host, out)
        window = KeyWindow(contentRect: NSRect(origin: .zero, size: size ?? host.fittingSize), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        front?.orderOut(nil)
        front = nil
        window.makeKeyAndOrderFront(nil)
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        front = window
        window.becomeKey()
        pump(0.4)
    }
    func fit() { window.setContentSize(host.fittingSize); pump(0.2) }
    func pump(_ t: Double = 0.12) {
        let end = Date().addingTimeInterval(t)
        while Date() < end {
            if let event = NSApp.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { NSApp.sendEvent(event) }
            host.layoutSubtreeIfNeeded()
            CATransaction.flush()
        }
    }
    func key(_ text: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
        for kind in [NSEvent.EventType.keyDown, .keyUp] {
            NSApp.postEvent(NSEvent.keyEvent(with: kind, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                             characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)!, atStart: false)
        }
        pump()
    }
    func tab(back: Bool = false) { key(back ? "\u{19}" : "\t", 48, back ? .shift : []) }
    func enter() { key("\r", 36) }
    func escape() { key("\u{1b}", 53) }
    func down() { key("\u{f701}", 125, [.function, .numericPad]) }
    var editor: NSTextView? { window.firstResponder as? NSTextView }
    func type(_ text: String) { for c in text { editor?.insertText(String(c), replacementRange: editor!.selectedRange()) }; pump() }
    func erase() { editor?.deleteBackward(nil); pump() }
    func click(_ at: NSPoint) {
        number += 1
        for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            NSApp.postEvent(NSEvent.mouseEvent(with: kind, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                               eventNumber: number, clickCount: 1, pressure: kind == .leftMouseDown ? 1 : 0)!, atStart: false)
        }
        pump(0.25)
    }
    func click(_ view: NSView, x: CGFloat? = nil, y: CGFloat? = nil) { click(view.convert(NSPoint(x: x ?? view.bounds.midX, y: y ?? view.bounds.midY), to: nil)) }
    func press(_ label: String) -> Bool {
        var hit: NSObject?
        func text(_ o: NSObject, _ name: String) -> String? { let s = NSSelectorFromString(name); return o.responds(to: s) ? o.perform(s)?.takeUnretainedValue() as? String : nil }
        func walk(_ e: Any, _ depth: Int) {
            guard hit == nil, depth < 80, let o = e as? NSObject else { return }
            if text(o, "accessibilityLabel") == label || text(o, "accessibilityTitle") == label { hit = o; return }
            let s = NSSelectorFromString("accessibilityChildren")
            guard o.responds(to: s), let list = o.perform(s)?.takeUnretainedValue() as? [Any] else { return }
            for c in list { walk(c, depth + 1) }
        }
        walk(host, 0)
        guard let hit = hit as? NSAccessibilityElementProtocol else { return false }
        let area = hit.accessibilityFrame()
        click(window.convertPoint(fromScreen: NSPoint(x: area.midX, y: area.midY)))
        return true
    }
    func shot(_ name: String) {
        pump(0.3)
        let size = host.bounds.size
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * 2, pixelsHigh: Int(size.height) * 2, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        rep.size = size
        host.cacheDisplay(in: host.bounds, to: rep)
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
        print("wrote", name, Int(size.width), Int(size.height))
    }
}

@main struct TagEditorBench {
    @MainActor static func notes(_ box: Fixture, _ lib: Library, _ out: String) throws {
        let id = "1020", other = "1021", song = lib.tracks[id]!
        func answer(_ stage: String, _ reply: String? = nil, _ steps: [[String: Any]] = [], to one: String = "1020", issue: String? = nil) throws -> Data {
            var all: [String: Any] = ["stage": stage, "answers": reply.map { [["id": one, "uuid": lib.tracks[one]!.uuid, "reply": $0, "steps": steps, "grid": [song.bpm, song.first]]] } ?? []]
            if let issue { all["issue"] = ["kind": "offline", "text": issue] }
            return try JSONSerialization.data(withJSONObject: all) + Data([10])
        }
        let place = box.folder.appendingPathComponent("tool"), tool = place.appendingPathComponent("review")
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        func put(_ name: String, _ data: Data) throws { try data.write(to: place.appendingPathComponent(name)) }
        let steps: [[String: Any]] = [["action": "Set C", "at": 48.0, "was": 32.0], ["action": "Key", "text": "9A", "from": song.key]]
        try put("now", JSONSerialization.data(withJSONObject: ["stage": "idle", "tracks": [[String: Any]](), "send": 0, "protected": 0, "other": 0]) + Data([10]))
        try put("asking", answer("astra")); try put("done", answer("failed", issue: "Codex cannot be reached. Check the connection, then retry."))
        try "#!/bin/bash\ncd \"$(dirname \"$0\")\"\nif [[ ${1:-} != note ]]; then cat now; exit; fi\necho \"$2\" >> reach\nsleep 0.5; cat asking; sleep 0.9; cat done\n".write(to: tool, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: tool.path)
        EditReviews.shared = EditReviews(tool: tool)
        NoteTalk.shared = NoteTalk(tool: tool)
        UserDefaults.standard.register(defaults: [CodexLink.key: true])
        let queue = ReviewQueue.shared
        lib.panel = nil
        lib.selected = id
        let desk = Desk(TrackInspector(lib: lib).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(13)), out, NSSize(width: 292, height: 760))
        func sees(_ words: String) -> Bool { says(words, in: desk.host) }
        func wait(_ limit: Double, _ done: () -> Bool) { let end = Date().addingTimeInterval(limit); while !done(), Date() < end { desk.pump(0.03) } }
        box.check("opening track info leaves the text alone", desk.editor == nil && sees("Note about this track"))
        desk.shot("note-empty")
        box.check("a click writes", desk.press("Note about this track") && desk.editor != nil)
        desk.type("The drop is 8 bars later.")
        desk.shot("note-typing")
        desk.escape()
        box.check("Escape lets go and keeps the words", desk.editor == nil && lib.tracks[id]!.notes.isEmpty && NoteDrafts.text([id]) == "The drop is 8 bars later.")
        lib.selected = other; desk.pump(0.2)
        box.check("another track has its own box", NoteDrafts.text([other]).isEmpty && NoteDrafts.text([id]) == "The drop is 8 bars later.")
        lib.selected = id; desk.pump(0.2)
        _ = desk.press("Note about this track"); desk.pump(0.1)
        desk.editor?.moveToEndOfDocument(nil)
        desk.key("\r", 36, .shift)
        desk.type("Its key is 9A.")
        box.check("Shift and Return start a line", desk.editor?.string == "The drop is 8 bars later.\nIts key is 9A." && queue.letter(id) == nil, desk.editor?.string ?? "none")
        desk.enter()
        box.check("Return sends", lib.tracks[id]!.notes == ["The drop is 8 bars later.\nIts key is 9A."] && queue.letter(id)?.note == lib.tracks[id]!.notes.last && queue.contains(lib.tracks[id]!) && !queue.asked(id)
                  && NoteDrafts.text([id]).isEmpty && lib.history.last?.action == "Analysis note", "\(lib.tracks[id]!.notes)")
        box.check("it says so", sees("Sending to review"))
        desk.shot("note-sending")
        wait(4) { sees("In review") }
        box.check("then that it is read", sees("In review"))
        desk.shot("note-review")
        wait(5) { !NoteTalk.shared.busy }; desk.pump(0.3)
        box.check("a failure says why", sees("Codex cannot be reached. Check the connection, then retry.") && queue.noted(id) && lib.tracks[id]!.hot["C"] == 32)
        desk.shot("note-failed")
        try put("done", answer("done", "C moves to bar 25 and the key is 9A now.", steps))
        box.check("Retry sends it again", desk.press("Send the note again") && NoteTalk.shared.busy)
        wait(6) { queue.letter(id)?.reply != nil }; desk.pump(0.4)
        let now = lib.tracks[id]!
        box.check("the track changes as written", now.hot["C"] == 48 && now.key == "9A" && lib.message.contains("changed as you wrote"), "\(now.hot) \(now.key) \(lib.message)")
        box.check("as your own cue, so the analysis learns from it", lib.history.contains { $0.action == "Set C" && $0.proposed.hot["C"] == 48 } && lib.settled(id).contains("C"))
        box.check("the answer stands under it", sees("Answer") && !sees("In review") && !queue.contains(now) && (try? String(contentsOf: place.appendingPathComponent("reach"), encoding: .utf8)) == "1020\n1020\n")
        desk.shot("note-answer")
        lib.undoBrowserEdit()
        box.check("one step undoes the whole correction", lib.tracks[id]!.key == song.key && lib.tracks[id]!.hot == song.hot && !lib.tracks[id]!.notes.isEmpty, "\(lib.tracks[id]!.hot) \(lib.tracks[id]!.key)")
        try put("done", answer("done", "Which drop do you mean?"))
        _ = desk.press("Note about this track"); desk.type("No, the other one."); desk.enter()
        wait(6) { queue.letter(id)?.reply != nil }; desk.pump(0.4)
        box.check("a second note follows the first", lib.tracks[id]!.notes.count == 2 && queue.items.filter { $0.id == id }.count == 1 && queue.letter(id)?.reply == "Which drop do you mean?" && lib.tracks[id]!.hot == song.hot)
        desk.shot("note-question")
        lib.dropNote(1, [id]); queue.withdraw(in: lib)
        box.check("a removed note is gone", lib.tracks[id]!.notes.count == 1 && queue.letter(id) == nil)
        lib.selectTracks([id, other]); desk.pump(0.3)
        box.check("different notes are told", sees("These tracks have different notes."))
        desk.shot("note-several")
        lib.dropNote(0, [id])
        let saved = UserDefaults.standard, reached = (try? String(contentsOf: place.appendingPathComponent("reach"), encoding: .utf8)) ?? ""
        func reach() -> String { String(((try? String(contentsOf: place.appendingPathComponent("reach"), encoding: .utf8)) ?? "").dropFirst(reached.count)) }
        func idle() { wait(6) { !NoteTalk.shared.busy && EditReviews.shared.started == nil }; desk.pump(0.3) }
        lib.selectTracks([id]); desk.pump(0.3)
        saved.set(false, forKey: CodexLink.key); desk.pump(0.2)
        SecondPass.shared.show(.found)
        _ = desk.press("Note about this track"); desk.type("The drop is 8 bars later."); desk.enter(); idle()
        box.check("a note stays here while Codex is off", sees("Saved on this Mac. Codex can answer if you turn it on and send this note.") && sees("Turn on Codex") && queue.letter(id)?.hold == "open" && !queue.noted && reach().isEmpty, reach())
        box.check("the button saves, it does not send", sees("Save note") && !sees("Send to review"))
        desk.shot("note-off")
        SecondPass.shared.show(.missing); CodexLink.shared.show(.missing); desk.pump(0.2)
        box.check("without Codex it says so", sees("Saved on this Mac. Codex is not installed.") && sees("Set up Codex"))
        desk.shot("note-missing")
        SecondPass.shared.show(.found); CodexLink.shared.show(.ready); desk.pump(0.2)
        box.check("the button opens Settings", desk.press("Turn on Codex") && lib.panel == .settings && SettingsPage.wanted == .analysis && CodexSpot.sought)
        let settings = Stand(SettingsView(lib: lib, room: 730).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain), NSSize(width: 880, height: 600))
        if let toggle = settings.find(CodexLevels.name) as? NSAccessibilityElementProtocol {
            let rect = settings.rig.window.convertFromScreen(toggle.accessibilityFrame())
            box.check("the level is visible without scrolling", settings.rig.root.bounds.contains(rect) && !rect.isEmpty && !(settings.rig.window.firstResponder is NSText), "\(rect)")
        } else { box.check("the level is there", false) }
        settings.shot(out, "note-settings")
        settings.rig.window.contentView = nil
        lib.panel = nil
        let kept = lib.addNote("No second drop.", [other])
        box.check("a second note waits too", queue.send(kept, in: lib) && EditReviews.shared.question?.text == "2 notes on this Mac. Send them to Codex?", EditReviews.shared.question?.text ?? "none")
        let savedQueue = place.appendingPathComponent("waiting.json")
        let local = ReviewQueue(savedQueue)
        box.check("a note written once for two tracks is counted once", local.send(lib.addNote("Move the first cue.", ["1007", "1008"]), in: lib) && local.question(in: lib)?.text == "1 note about 2 tracks on this Mac. Send it to Codex?")
        let reopened = ReviewQueue(savedQueue)
        box.check("reopening keeps notes on this Mac", !reopened.noted && reopened.question(in: lib) == local.question(in: lib))
        box.check("keeping the note survives another launch", reopened.settle(.keep, in: lib) && ReviewQueue(savedQueue).items.map(\.hold) == ["kept", "kept"])
        try FileManager.default.removeItem(at: savedQueue)
        try FileManager.default.createDirectory(at: savedQueue, withIntermediateDirectories: true)
        box.check("a write failure cannot release a note", !reopened.settle(.send, ["1007"], in: lib) && !reopened.noted)
        lib.message = ""
        SecondPass.shared.turn(true); SecondPass.shared.show(.ready); desk.pump(0.3)
        box.check("turning Codex on sends nothing", !NoteTalk.shared.busy && !queue.noted && reach().isEmpty && sees("Not sent yet."))
        desk.shot("note-open")
        do {
            let ask = Desk(CodexOffer().padding(24).frame(width: 640, alignment: .top).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(14)), out, NSSize(width: 640, height: 480))
            box.check("the question names how many would go", says("2 notes on this Mac. Send them to Codex?", in: ask.host) && says("Send them", in: ask.host))
            box.check("the promise stands above it", says(CodexOffer.words, in: ask.host))
            ask.shot("codex-waiting")
            box.check("Keep them here keeps them", ask.press("Keep them here") && queue.letter(id)?.hold == "kept" && queue.letter(other)?.hold == "kept" && EditReviews.shared.question == nil && !NoteTalk.shared.busy)
            ask.shot("codex-kept")
            ask.window.contentView = NSView()
        }
        let again = Desk(TrackInspector(lib: lib).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(13)), out, NSSize(width: 292, height: 760))
        box.check("a kept note says so", says("Kept on this Mac.", in: again.host) && reach().isEmpty)
        again.shot("note-kept")
        try put("done", answer("done", "C moves to bar 25 now."))
        box.check("one note can still be sent", again.press("Send this note to review") && NoteTalk.shared.busy && queue.letter(id)?.hold == nil && queue.letter(other)?.hold == "kept")
        wait(6) { queue.letter(id)?.reply != nil }
        box.check("and gets its answer", queue.letter(id)?.reply == "C moves to bar 25 now." && reach() == "1020\n", reach())
        SecondPass.shared.turn(false)
        _ = queue.send(lib.addNote("Its key is 9A.", [other]), in: lib)
        SecondPass.shared.turn(true)
        EditReviews.shared.decide(true)
        box.check("Send them sends what waited", queue.letter(other)?.hold == nil && queue.noted && NoteTalk.shared.busy)
        SecondPass.shared.turn(false)
        box.check("turning Codex off holds what did not go out", queue.letter(other)?.hold == "open" && !queue.noted && !NoteTalk.shared.busy)
        idle()
        saved.removeObject(forKey: CodexLink.key)
        SecondPass.shared.show(.unknown); CodexLink.shared.show(.unknown)
        for one in [id, other] { while !lib.tracks[one]!.notes.isEmpty { lib.dropNote(0, [one]) } }
        queue.withdraw(in: lib)
        again.window.contentView = NSView()
        lib.selectTracks([]); lib.selected = nil
        EditReviews.shared = EditReviews(); NoteTalk.shared = NoteTalk()
        desk.window.contentView = NSView(); desk.pump(0.1)
    }
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        defer { UserDefaults.standard.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        swap(NSWindow.self, NSSelectorFromString("orderWindow:relativeTo:"), #selector(NSWindow.benchOrder(_:relativeTo:)))
        swap(NSWindow.self, NSSelectorFromString("setAlphaValue:"), #selector(NSWindow.benchAlpha(_:)))
        swap(NSApplication.self, NSSelectorFromString("keyWindow"), #selector(NSApplication.benchKeyWindow))
        swap(NSApplication.self, NSSelectorFromString("isActive"), #selector(NSApplication.benchActive))
        _ = app.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: true as NSNumber, with: "AXEnhancedUserInterface")
        let out = CommandLine.arguments.last!

        let box = try Fixture(60), names = ["Night Drive", "Low Tide", "Paper Moon", "Glass", "Northern Line"]
        for n in box.tracks.indices {
            box.tracks[n].merge(["title": "\(names[n % 5]) \(n)", "artist": ["Nørth Line", "Northern Kid", "Line Out", "Ada Berg"][n % 4], "album": n < 12 ? "Blue Hour" : n % 3 == 0 ? "Bluebird" : "",
                                 "albumArtist": n < 12 ? "Various Artists" : "", "remixer": n % 7 == 0 ? "Ada Berg" : "", "label": ["Own Label", "Other"][n % 2], "genre": ["DNB", "TECHNO", "UKG"][n % 3],
                                 "released": String(format: "2026-%02d-%02d", n % 12 + 1, n % 28 + 1), "year": 2026, "track": n < 12 ? n + 1 : 0, "disc": n < 12 ? 1 : 0, "comment": n < 6 ? "white label" : "",
                                 "composer": n == 3 ? "Ada Berg" : "", "isrc": n == 3 ? "NOX012600003" : ""]) { $1 }
        }
        try box.write()
        let lib = try box.library(), sheet = TagSheet.shared
        lib.choose("all")
        func open(_ ids: [String], more: Bool = false) -> Desk {
            lib.panel = nil
            sheet.more = more
            lib.editTags(ids)
            let desk = Desk(StudioSheet(lib: lib, panel: .tags).environmentObject(StudioTiming()), out)
            desk.fit()
            box.wait { sheet.shelf != nil }
            return desk
        }
        func close(_ desk: Desk) { desk.window.contentView = NSView(); desk.pump(0.1); lib.panel = nil }
        func said(_ field: String) -> String { sheet.views.object(forKey: field as NSString)?.stringValue ?? "none" }
        func place(_ field: String) -> NSView { sheet.views.object(forKey: field as NSString) ?? NSView() }
        let one = "1003", crowd = (0..<12).map { "\(1000 + $0)" }
        if CommandLine.arguments.contains("notes") { try notes(box, lib, out); box.finish() }

        var desk = open([one])
        let start = lib.tracks[one]!
        box.check("the window opens and nothing is active", lib.panel == .tags && desk.editor == nil && sheet.focus == nil)
        box.check("every common tag is there", ["title", "artist", "album", "albumArtist", "remixer", "label", "genre", "key", "released", "year", "track", "disc", "comment"].allSatisfy { said($0) == sheet.text($0) }
                  && said("album") == "Blue Hour" && said("track") == "4" && said("released") == "2026-04-04" && said("key") == "8A", "\(said("track")) \(said("released")) \(said("key"))")
        box.check("the rare ones are folded", sheet.views.object(forKey: "composer") == nil)
        desk.shot("one")
        desk.tab()
        box.check("tab goes to the title", sheet.focus == "title" && desk.editor?.string == start.title && desk.editor?.selectedRange().length == (start.title as NSString).length, "\(sheet.focus ?? "none")")
        desk.type("Night Bus")
        desk.tab()
        box.check("tab goes on", sheet.focus == "artist" && sheet.text("title") == "Night Bus" && said("title") == "Night Bus")
        desk.type("nor")
        box.check("suggestions come up", sheet.rows == [.value("Nørth Line"), .value("Northern Kid")] && sheet.lead, "\(sheet.rows)")
        desk.shot("suggest")
        desk.tab()
        box.check("tab takes the first one", sheet.text("artist") == "Nørth Line" && said("artist") == "Nørth Line" && sheet.focus == "album" && sheet.rows.isEmpty, "\(sheet.text("artist")) \(sheet.focus ?? "none")")
        desk.type("bl")
        desk.down(); desk.down()
        box.check("down goes on", sheet.picked == 1 && sheet.rows == [.value("Bluebird"), .value("Blue Hour")], "\(sheet.rows)")
        desk.key("\u{f700}", 126, [.function, .numericPad])
        box.check("up goes back", sheet.picked == 0, "\(sheet.picked ?? -1) of \(sheet.rows)")
        desk.enter()
        box.check("return takes a chosen one and stays", sheet.text("album") == "Bluebird" && lib.panel == .tags && sheet.focus == "album", sheet.text("album"))
        desk.tab(); desk.tab(); desk.tab()
        box.check("the label is next", sheet.focus == "label", sheet.focus ?? "none")
        desk.type("own")
        if let area = sheet.area { desk.click(area, x: 40, y: TagSheet.edge + TagSheet.row / 2) }
        box.check("a click takes one", sheet.text("label") == "Own Label" && said("label") == "Own Label" && sheet.rows.isEmpty, "\(sheet.text("label")) \(said("label"))")
        box.check("and the field goes on", sheet.focus == "label" && desk.editor?.selectedRange() == NSRange(location: 9, length: 0), "\(sheet.focus ?? "none")")
        desk.type("s"); desk.erase()
        box.check("nothing is offered after a delete", !sheet.lead)
        desk.tab(); desk.tab(); desk.tab()
        desk.type(Region.monthFirst() ? "03/26/2024" : "26/03/2024"); desk.tab()
        box.check("a date is tidied and the year follows", sheet.focus == "year" && sheet.text("released") == "2024-03-26" && sheet.text("year") == "2024" && desk.editor?.string == "2024", "\(sheet.text("released")) \(sheet.text("year"))")
        desk.type("99"); desk.tab()
        box.check("a wrong year is named", sheet.problem == "Use four digits for the year." && sheet.focus == "track", sheet.problem ?? "none")
        desk.shot("problem")
        desk.type("7"); desk.enter()
        box.check("return does not save it", lib.panel == .tags && lib.history.isEmpty && sheet.focus == "year", "\(sheet.focus ?? "none")")
        desk.type("2023")
        desk.escape()
        box.check("escape leaves the field", desk.editor == nil && sheet.focus == nil && lib.panel == .tags && sheet.text("year") == "2023")
        desk.enter()
        let saved = lib.tracks[one]!
        box.check("return saves and closes", lib.panel == nil && saved.title == "Night Bus" && saved.artist == "Nørth Line" && saved.album == "Bluebird" && saved.label == "Own Label" && saved.released == "2024-03-26"
                  && saved.year == 2023 && saved.track == 7, "\(saved.title) \(saved.album) \(saved.released) \(saved.year ?? 0) \(saved.track ?? 0)")
        box.check("nothing else changed", saved.albumArtist == "Various Artists" && saved.composer == "Ada Berg" && saved.isrc == start.isrc && saved.disc == 1 && saved.genre == start.genre && saved.color == start.color
                  && saved.comment == start.comment && saved.key == start.key && saved.sameCues(start))
        box.check("it is one step", lib.history.count == 1, "\(lib.history.map(\.action))")
        print("     action:", lib.history.last?.action ?? "none")
        close(desk)
        box.check("undo takes all of it back", lib.undoBrowserEdit() && lib.tracks[one] == start)

        desk = open([one])
        desk.tab(); desk.type("Draft"); desk.escape(); desk.escape()
        box.check("a second escape closes and saves nothing", lib.panel == nil && lib.tracks[one] == start)
        close(desk)
        desk = open([one])
        box.check("what was typed is still there", sheet.text("title") == "Draft" && sheet.dirty)
        box.check("revert", desk.press("Revert") && sheet.text("title") == start.title && !sheet.dirty)
        box.check("a click in a field", { desk.click(place("genre"), x: 4); return sheet.focus == "genre" }(), sheet.focus ?? "none")
        desk.type("dn")
        box.check("genres are offered", sheet.rows.first == .value("DNB"))
        desk.click(NSPoint(x: 8, y: 200))
        box.check("a click beside it ends editing", desk.editor == nil && sheet.focus == nil && sheet.rows.isEmpty && sheet.text("genre") == "dn")
        box.check("more opens", desk.press("More fields") && sheet.views.object(forKey: "isrc") != nil)
        desk.fit(); desk.shot("more")
        desk.click(place("isrc")); desk.editor?.selectAll(nil); desk.type("no-x01-26-00009"); desk.tab()
        box.check("tab starts again at the top", sheet.focus == "title" && sheet.text("isrc") == "NOX012600009", sheet.focus ?? "none")
        desk.tab(back: true)
        box.check("shift tab goes back", sheet.focus == "isrc")
        desk.click(place("composer")); desk.editor?.selectAll(nil); desk.type("ada")
        box.check("composers come from all names", sheet.rows == [.value("Ada Berg")], "\(sheet.rows)")
        desk.escape()
        box.check("save", desk.press("Save") && lib.panel == nil && lib.tracks[one]!.isrc == "NOX012600009" && lib.tracks[one]!.genre == "dn" && lib.tracks[one]!.composer == "ada")
        close(desk)
        lib.undoBrowserEdit()
        box.check("undo", lib.tracks[one] == start)

        lib.arrange("title")
        let order = lib.entries.map(\.track), second = order[1], third = order[2]
        lib.select(lib.entries[1])
        desk = open([second])
        desk.tab(); desk.type("Zz moved"); desk.tab(); desk.tab()
        desk.key("\u{f701}", 125, [.command, .function, .numericPad])
        box.check("the next track, in the order of the list", sheet.ids == [third] && lib.selected == third && lib.tracks[second]!.title == "Zz moved", "\(sheet.ids) \(third)")
        box.check("the same field is active and shows its value", sheet.focus == "album" && desk.editor?.string == lib.tracks[third]!.album && said("title") == lib.tracks[third]!.title, "\(sheet.focus ?? "none") \(desk.editor?.string ?? "none")")
        desk.escape()
        box.check("the previous one by click", desk.press("Previous track") && sheet.ids == [lib.entries[lib.entries.firstIndex { $0.track == third }! - 1].track], "\(sheet.ids)")
        desk.escape()
        box.check("escape closes", lib.panel == nil)
        close(desk)
        lib.undoBrowserEdit()
        lib.arrange("title"); lib.arrange("title")

        desk = open(crowd)
        box.check("several: shared and mixed", said("album") == "Blue Hour" && sheet.prompt("artist") == "Mixed" && said("artist") == "" && sheet.prompt("track") == "Mixed" && sheet.prompt("label") == "Mixed" && !sheet.dirty)
        desk.shot("several")
        desk.tab()
        box.check("a mixed field offers what is there", sheet.focus == "artist" && sheet.rows.count == 5 && sheet.rows.last == .empty, "\(sheet.rows)")
        desk.shot("values")
        desk.tab(); desk.tab(); desk.tab(); desk.tab()
        box.check("tab alone changes nothing", sheet.focus == "label" && !sheet.dirty)
        desk.type("Own Label"); desk.escape()
        box.check("a count of what will change", sheet.changed == 6, "\(sheet.changed)")
        desk.click(place("comment"), x: 60, y: 14)
        box.check("comments: leave empty", sheet.rows == [.value("white label"), .empty], "\(sheet.rows)")
        desk.down(); desk.down(); desk.enter(); desk.escape()
        box.check("shown as empty for all", sheet.prompt("comment") == "Empty for all")
        desk.click(place("track"))
        box.check("track offers counting", sheet.rows.first == .count(1, 12), "\(sheet.rows)")
        desk.type("3")
        box.check("from any number", sheet.rows.first == .count(3, 14), "\(sheet.rows)")
        if let area = sheet.area { desk.click(area, x: 40, y: TagSheet.edge + TagSheet.row / 2) }
        box.check("counting is shown", sheet.counting && sheet.text("track") == "3" && sheet.suffix("track") == "to 14", "\(sheet.text("track")) \(sheet.suffix("track"))")
        desk.shot("count")
        let before = crowd.map { lib.tracks[$0]! }
        desk.enter()
        box.check("saved for all", lib.panel == nil && crowd.map { lib.tracks[$0]!.track } == Array(3...14) && crowd.allSatisfy { lib.tracks[$0]!.label == "Own Label" && (lib.tracks[$0]!.comment ?? "") == "" })
        box.check("the rest stayed", zip(crowd, before).allSatisfy { let now = lib.tracks[$0]!; return now.artist == $1.artist && now.title == $1.title && now.album == $1.album && now.year == $1.year && now.released == $1.released && now.genre == $1.genre })
        close(desk)
        lib.undoBrowserEdit()
        box.check("undo in one step", crowd.map { lib.tracks[$0]! } == before)

        let info = Desk(TrackInspector(lib: lib).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(13)), out, NSSize(width: 292, height: 720))
        lib.panel = nil
        lib.selected = one
        info.shot("info")
        box.check("track info opens it", info.press("Edit metadata") && lib.panel == .tags && sheet.ids == [one])
        lib.panel = nil; sheet.shut()
        lib.selectTracks(crowd)
        info.shot("infos")
        box.check("for all selected", info.press("Edit metadata") && Set(sheet.ids) == Set(crowd))
        lib.panel = nil; sheet.shut()

        try notes(box, lib, out)
        func items(_ ids: [String]) -> [NSMenuItem] { TrackMenu(lib: lib, song: lib.tracks[ids[0]]!, ids: ids).build().items }
        box.check("the menu", items([one]).contains { $0.title == "Edit metadata…" } && items(crowd).contains { $0.title == "Edit metadata for 12 tracks…" })
        let row = items(crowd).first { $0.title.hasPrefix("Edit metadata") }!
        app.sendAction(row.action!, to: row.target, from: row)
        box.check("opens from the menu", lib.panel == .tags && sheet.ids == crowd)
        lib.panel = nil; sheet.shut()

        let pair = try Fixture(2)
        pair.change("1000", ["comment": "old /* VOX */"])
        pair.change("1001", ["comment": "new"])
        try pair.write()
        try Data(#"{"version":1,"groups":[[3,"Mood"]],"tags":[[10,3,"VOX"]],"tracks":[["1000",[10]],["1001",[]]],"taken":[10]}"#.utf8).write(to: pair.folder.appendingPathComponent("tags.json"))
        let tagged = try pair.library()
        sheet.open(["1000", "1001"], in: tagged)
        sheet.type("new", in: "comment")
        box.check("one changed comment in a batch keeps its My Tag", sheet.changed == 1 && sheet.save() && tagged.tracks["1000"]?.comment == "new /* VOX */" && tagged.mytags.marks(["1000"])[10] == 1)
        sheet.shut()
        try FileManager.default.removeItem(at: pair.folder)

        let mass = try Fixture(12_000)
        for n in mass.tracks.indices {
            mass.tracks[n].merge(["artist": "Artist \(n / 2) Ståle", "album": "Album \(n / 3)", "albumArtist": "VA \(n % 50)", "label": "Label \(n % 900)", "genre": "G\(n % 20)", "composer": "Writer \(n)"]) { $1 }
        }
        try mass.write()
        let large = try mass.library()
        func time(_ name: String, _ most: Double, _ work: () -> Void) {
            var all = [Double]()
            for _ in 0..<5 { let from = CACurrentMediaTime(); work(); all.append((CACurrentMediaTime() - from) * 1000) }
            let middle = all.sorted()[2]
            print(String(format: "     %@: %.2f ms", name, middle))
            box.check(name + " is fast", middle < most, "\(middle)")
        }
        let values = large.tracks.values
        time("reading 12,000 songs for suggestions", 400) { _ = TagShelf(values) }
        let shelf = TagShelf(values)
        for typed in ["a", "artist 1", "stale", "zzz"] { time("suggestions for " + typed, 16) { _ = shelf.hints(0, 0, typed) } }
        time("opening one", 30) { sheet.open(["1500"], in: large) }
        time("a key press in one", 4) { sheet.type("Artist \(Int.random(in: 0..<999))", in: "artist") }
        sheet.revert()
        time("opening all 12,000", 600) { sheet.open(large.allIDs, in: large) }
        time("a key press for all 12,000", 120) { sheet.type("New \(Int.random(in: 0..<999))", in: "label") }
        sheet.revert(); sheet.shut()
        try? FileManager.default.removeItem(at: mass.folder)
        box.finish()
    }
}
