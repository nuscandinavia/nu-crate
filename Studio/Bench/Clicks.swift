import AppKit
import SwiftUI
import StudioKit

nonisolated(unsafe) var revealed = 0
extension NSWorkspace {
    @objc func studioBenchReveal(_ urls: [URL]) { revealed += 1 }
}
final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

@main struct Clicks {
    @MainActor static func main() throws {
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        method_exchangeImplementations(class_getInstanceMethod(NSWorkspace.self, #selector(NSWorkspace.activateFileViewerSelecting(_:)))!,
                                       class_getInstanceMethod(NSWorkspace.self, #selector(NSWorkspace.studioBenchReveal(_:)))!)
        let lib = try Library()
        lib.choose("all")
        let size = NSSize(width: 1266, height: 420)
        let view = BrowserTable(lib: lib).foregroundStyle(.white).background(Color.black).tint(.white).font(.system(size: 13.5)).buttonStyle(.plain)
            .studioFocusBoundary {}
        let host = NSHostingView(rootView: view)
        host.safeAreaRegions = []
        let window = KeyWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.setContentSize(size)
        window.alphaValue = 0
        window.ignoresMouseEvents = false
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        window.orderBack(nil)
        func pump(_ t: Double = 0.12) {
            let end = Date().addingTimeInterval(t)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004)); host.layoutSubtreeIfNeeded(); CATransaction.flush() }
        }
        pump(0.5)
        let l = BrowserSpans(BrowserArrangement(), available: 1266, fill: true)
        var x = [String: CGFloat]()
        for (i, column) in l.columns.enumerated() { x[column.rawValue] = l.x[i] + l.width[i] / 2 }
        x["gap"] = l.x[1] + l.width[1] + 3.5
        func place(_ column: String, _ row: Int, _ dx: CGFloat = 0, _ dy: CGFloat = 0) -> NSPoint {
            NSPoint(x: x[column]! + dx, y: size.height - (32 + (CGFloat(row) + 0.5) * CGFloat(RowSize.initial) + dy))
        }
        var number = 0
        var target: NSView?
        setvbuf(stdout, nil, _IOLBF, 0)
        print("window number", window.windowNumber, "first mouse", host.hitTest(NSPoint(x: 400, y: 300))?.acceptsFirstMouse(for: nil) ?? false, "hit", host.hitTest(NSPoint(x: 400, y: 300)).map { String(describing: type(of: $0)) } ?? "none")
        func send(_ type: NSEvent.EventType, _ p: NSPoint, _ count: Int) {
            number += 1
            let e = NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                       context: nil, eventNumber: number, clickCount: count, pressure: type == .leftMouseUp ? 0 : 1)!
            app.postEvent(e, atStart: false)
        }
        func click(_ p: NSPoint, _ times: Int = 1) {
            for n in 1...times {
                send(.leftMouseDown, p, n); send(.leftMouseUp, p, n)
                let end = Date().addingTimeInterval(0.06)
                while Date() < end { if let e = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { app.sendEvent(e) } }
            }
        }
        func field() -> BrowserEditor.Field? {
            var hit: BrowserEditor.Field?
            func walk(_ v: NSView) { if let f = v as? BrowserEditor.Field, f.window != nil, f.alphaValue > 0 { hit = f }; v.subviews.forEach(walk) }
            walk(host)
            return hit
        }
        func state(_ name: String) {
            let f = field()
            let s = lib.selectedIndex.map { "\($0)" } ?? "none"
            let song = lib.tracks[lib.entries[2].track]!
            print(name.padding(toLength: 44, withPad: " ", startingAt: 0), "selected \(s), decks \(lib.units.prefix(2).map { d in d.id.isEmpty ? "-" : String(lib.entries.firstIndex { $0.track == d.id } ?? -1) }), editor \(f.map { $0.accessibilityLabel() ?? "?" } ?? "none") [\(f?.stringValue ?? "")], focus \(window.firstResponder is NSTextView ? "text" : "neutral"), row 2 rating \(song.rating) title \(song.title.prefix(12)) artist \(song.artist.prefix(10)), edits \(lib.history.count), reveals \(revealed), message [\(lib.message)]")
        }
        func reset() { window.makeFirstResponder(nil); pump(0.05); lib.message = ""; pump(0.05) }
        state("start")
        func heard(_ name: String, _ pass: Bool) { print(pass ? "ok  " : "FAIL", name, SongPreview.shared.song ?? "none", SongPreview.shared.position) }
        let preview = SongPreview.shared
        func track(_ n: Int) -> Song { lib.tracks[lib.entries[n].track]! }
        click(place("preview", 3, 50)); pump(0.05)
        let part = (50 + (l.width[l.columns.firstIndex(of: .preview)!] - 10) / 2) / (l.width[l.columns.firstIndex(of: .preview)!] - 10)
        heard("a click on a waveform previews from there", preview.song == track(3).id && abs(preview.position / track(3).duration - part) < 0.02 && lib.selectedIndex == 3 && lib.units[0].id != track(3).id)
        click(place("preview", 3, -50)); pump(0.05)
        heard("another click jumps", preview.song == track(3).id && abs(preview.position / track(3).duration - (1 - part)) < 0.02)
        click(place("preview", 4)); pump(0.05)
        heard("another song takes over", preview.song == track(4).id)
        click(place("title", 6)); pump(0.05)
        heard("choosing another row leaves it on", preview.song == track(4).id && lib.selectedIndex == 6)
        click(place("position", 4)); pump(0.05)
        heard("its number stops it", preview.song == nil)
        click(place("preview", 5), 2); pump()
        heard("a double click loads and stays quiet", preview.song == nil && lib.units[lib.active - 1].id == track(5).id)
        lib.message = ""
        click(place("gap", 1)); pump(); state("click row gap, row 1")
        click(place("position", 2)); pump(); state("click position, row 2")
        click(place("preview", 3), 2); pump(); state("double click preview, row 3")
        click(place("time", 4), 2); pump(); state("double click time, row 4")
        click(place("tag", 5)); pump(); state("click tag column, row 5")
        click(place("title", 2)); pump(0.5); state("click title, row 2")
        click(place("title", 2), 2); pump(); state("double click title, row 2")
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("Renamed A", replacementRange: e.selectedRange()); pump(0.05); _ = f.control(f, textView: e, doCommandBy: #selector(NSResponder.insertNewline(_:))) }
        pump(); state("type and return")
        click(place("artist", 2), 2); pump(); state("double click artist, row 2")
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("Nobody", replacementRange: e.selectedRange()); pump(0.05); _ = f.control(f, textView: e, doCommandBy: #selector(NSResponder.cancelOperation(_:))) }
        pump(); state("type and escape")
        click(place("artist", 2), 2); pump()
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("Somebody", replacementRange: e.selectedRange()); pump(0.05) }
        click(place("gap", 6)); pump(); state("type and click another row")
        click(place("title", 2), 2); pump()
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("Renamed B", replacementRange: e.selectedRange()); pump(0.05) }
        lib.arrange("BPM"); pump(); lib.arrange("Order"); pump(); state("type, then list reorders")
        var scroller: NSScrollView?
        func walk(_ v: NSView) { if let s = v as? NSScrollView, (s.documentView?.frame.height ?? 0) > 5000 { scroller = s }; v.subviews.forEach(walk) }
        walk(host)
        if let s = scroller { s.contentView.scroll(to: .zero); s.reflectScrolledClipView(s.contentView) }
        pump(0.3)
        reset()
        click(place("preview", 1), 2); pump(); state("double click preview, row 1")
        reset()
        click(place("rating", 2, 2 * 17)); pump(0.6); state("click empty star 5, row 2")
        click(place("rating", 2, 2 * 17), 2); pump(0.6); state("double click empty star 5")
        click(place("rating", 2, -17)); pump(0.6); state("click star 2")
        click(place("rating", 2, 17)); pump(0.6); state("click empty star 4")
        click(place("rating", 2, -17), 2); pump(0.6); state("double click star 2")
        click(place("rating", 2, -17)); pump(0.6); state("click star 2 again")
        click(place("title", 1), 2); pump(); state("double click title, row 1")
        click(place("bpm", 1), 2); pump(); state("double click bpm, row 1 while editing title")
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("9999", replacementRange: e.selectedRange()); pump(0.05); _ = f.control(f, textView: e, doCommandBy: #selector(NSResponder.insertNewline(_:))) }
        pump(); state("invalid bpm")
        reset()
        click(place("art", 5)); pump(0.9); state("click art, row 5")
        click(place("art", 7), 2); pump(0.9); state("double click art, row 7")
        click(place("location", 6), 2); pump(0.9); state("double click location, row 6")
        print("interval", NSEvent.doubleClickInterval); click(place("location", 5)); pump(3); state("click location, row 5")
        click(place("title", 2), 2); pump()
        if let f = field(), let e = f.currentEditor() as? NSTextView { e.selectAll(nil); e.insertText("Renamed C", replacementRange: e.selectedRange()); pump(0.05) }
        if let s = scroller { s.contentView.scroll(to: NSPoint(x: 0, y: CGFloat(RowSize.initial) * 4000)); s.reflectScrolledClipView(s.contentView) }
        pump(0.4); state("type, then scroll far away")
        if let s = scroller { s.contentView.scroll(to: .zero); s.reflectScrolledClipView(s.contentView) }
        pump(0.3); state("scroll back")
        exit(0)
    }
}
