import SwiftUI
import StudioKit

struct DeckGrip: ViewModifier {
    let id: String
    let number: Int
    @Environment(\.trackMenu) private var lib

    @MainActor static private(set) var lifted: (deck: Int, id: String)?
    @MainActor private static var forget: DispatchWorkItem?

    @MainActor static func returns(_ id: String, to number: Int) -> Bool { lifted.map { $0.deck == number && $0.id == id } ?? false }

    func body(content: Content) -> some View {
        content.background(Handle(number: number) { [lib, id, number] in
            guard let lib, let song = lib.song(on: lib.units[number - 1]), song.id == id else { return nil }
            return song
        })
    }

    struct Stop: NSViewRepresentable {
        final class Mark: NSView {
            @MainActor static let all = NSHashTable<Mark>.weakObjects()
            override func hitTest(_ point: NSPoint) -> NSView? { nil }
            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                if window == nil { Self.all.remove(self) } else { Self.all.add(self) }
            }
        }
        func makeNSView(context: Context) -> Mark { Mark() }
        func updateNSView(_ view: Mark, context: Context) {}
    }

    private struct Handle: NSViewRepresentable {
        let number: Int
        let song: () -> Song?

        final class Area: NSView, NSDraggingSource {
            var handle: Handle?
            private var mouse: Any?, press: NSEvent?
            override func hitTest(_ point: NSPoint) -> NSView? { nil }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                if let mouse { NSEvent.removeMonitor(mouse); self.mouse = nil }
                press = nil
                guard window != nil else { return }
                mouse = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseDragged, .leftMouseUp]) { [weak self] event in
                    self.map { $0.follow(event) } ?? event
                }
            }

            deinit { if let mouse { NSEvent.removeMonitor(mouse) } }

            private func takes(_ event: NSEvent) -> Bool {
                guard let window, event.window === window, window.attachedSheet == nil, !event.modifierFlags.contains(.control),
                      bounds.contains(convert(event.locationInWindow, from: nil)) else { return false }
                return !Stop.Mark.all.allObjects.contains { $0.window === window && $0.bounds.contains($0.convert(event.locationInWindow, from: nil)) }
            }

            private func follow(_ event: NSEvent) -> NSEvent? {
                guard event.type == .leftMouseDragged else {
                    press = event.type == .leftMouseDown && takes(event) ? event : nil
                    return event
                }
                guard let press, event.window === window, let handle else { return event }
                let from = press.locationInWindow, to = event.locationInWindow
                guard hypot(to.x - from.x, to.y - from.y) >= 4 else { return event }
                self.press = nil
                guard let song = handle.song() else { return event }
                release(event)
                lift(song, handle.number, press)
                return nil
            }

            private func release(_ event: NSEvent) {
                for type in [NSEvent.EventType.leftMouseDragged, .leftMouseUp] {
                    guard let away = NSEvent.mouseEvent(with: type, location: NSPoint(x: -4000, y: -4000), modifierFlags: [], timestamp: event.timestamp,
                                                        windowNumber: event.windowNumber, context: nil, eventNumber: event.eventNumber, clickCount: 1, pressure: 0) else { continue }
                    window?.sendEvent(away)
                }
            }

            private func lift(_ song: Song, _ deck: Int, _ press: NSEvent) {
                DeckGrip.forget?.cancel()
                DeckGrip.lifted = (deck, song.id)
                let cover = [72, 160].lazy.compactMap { TrackArt.cached(song.path, song.artwork, width: $0, override: song.artOverride) }.first
                let item = NSDraggingItem(pasteboardWriter: (DeckDropTarget.prefix + song.id) as NSString), image = BrowserRows.card(song, cover)
                let start = convert(press.locationInWindow, from: nil)
                item.setDraggingFrame(NSRect(x: start.x - 20, y: start.y - image.size.height / 2, width: image.size.width, height: image.size.height), contents: image)
                beginDraggingSession(with: [item], event: press, source: self)
            }

            func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }

            func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
                let work = DispatchWorkItem { DeckGrip.lifted = nil }
                DeckGrip.forget = work
                DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: work)
            }
        }

        func makeNSView(context: Context) -> Area { Area() }
        func updateNSView(_ view: Area, context: Context) { view.handle = self }
    }
}
