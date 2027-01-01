import AppKit
import SwiftUI
import os

extension View {
    /// Give each window a neutral initial responder without adding a tab stop.
    func studioFocusBoundary(onEscape: @escaping () -> Void) -> some View {
        studioEscape { onEscape(); return true }
    }
    func studioEscape(_ handle: @escaping () -> Bool) -> some View {
        background(StudioFocusBoundary(onEscape: handle))
    }
}

@MainActor enum StudioEscape {
    fileprivate static let anchors = NSHashTable<StudioFocusBoundary.Anchor>.weakObjects()
    private struct Shown { weak var popover: NSPopover? }
    private static var shown = [Shown]()
    private static var monitor: Any?
    static var first: () -> Bool = { false }
    private static let log = Logger(subsystem: "local.nucrate", category: "escape")

    static func pressed(_ event: NSEvent) -> Bool {
        (event.keyCode == 53 || event.charactersIgnoringModifiers == "\u{1b}") && !event.modifierFlags.contains(.command)
    }

    fileprivate static func install() {
        guard monitor == nil else { return }
        StudioFront.install()
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            nonisolated(unsafe) let key = event
            return MainActor.assumeIsolated {
                guard pressed(key) else { return false }
                let done = route(key)
                log.notice("escape \(key.isARepeat ? "held" : done ? "handled" : "passed on", privacy: .public), key \(key.keyCode), flags \(key.modifierFlags.rawValue), window \(key.window == nil ? "none" : "own", privacy: .public)")
                return done
            } ? nil : event
        }
        NotificationCenter.default.addObserver(forName: NSPopover.willShowNotification, object: nil, queue: nil) { note in
            let popover = note.object as? NSPopover
            MainActor.assumeIsolated { shown.append(Shown(popover: popover)) }
        }
        NotificationCenter.default.addObserver(forName: NSPopover.didCloseNotification, object: nil, queue: nil) { note in
            let popover = note.object as? NSPopover
            MainActor.assumeIsolated { shown.removeAll { $0.popover == nil || $0.popover === popover } }
        }
    }

    private static func route(_ event: NSEvent) -> Bool {
        guard NSApp.modalWindow == nil,
              let window = event.window ?? NSApp.keyWindow ?? NSApp.mainWindow
                ?? anchors.allObjects.compactMap(\.window).first(where: \.isVisible) else { return false }
        if !event.isARepeat, first() { return true }
        let front = innermost(of: window)
        for place in [window, front.window] {
            guard let editor = place.firstResponder as? NSTextView else { continue }
            if editor.hasMarkedText() { return false }
            if event.isARepeat { return true }
            guard editor.isEditable else { place.makeFirstResponder(anchor(in: place)); continue }
            editor.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
            if place.firstResponder is NSTextView { place.makeFirstResponder(anchor(in: place)) }
            return true
        }
        if event.isARepeat { return true }
        if let popover = front.popover { popover.performClose(nil); return true }
        if anchors.allObjects.contains(where: { $0.window === front.window && $0.onEscape?() == true }) { return true }
        guard front.window !== event.window else { return false }
        if !front.window.performKeyEquivalent(with: event) { front.window.sendEvent(event) }
        return true
    }

    static func clear(_ window: NSWindow) {
        shown.compactMap(\.popover).filter { $0.contentViewController?.view.window?.parent === window }.forEach { $0.performClose(nil) }
    }

    private static func innermost(of window: NSWindow) -> (window: NSWindow, popover: NSPopover?) {
        var window = window, popover: NSPopover?
        while let parent = window.sheetParent ?? window.parent { window = parent }
        while true {
            if let sheet = window.attachedSheet { (window, popover) = (sheet, nil); continue }
            guard let next = shown.last(where: { $0.popover?.isShown == true && $0.popover?.contentViewController?.view.window?.parent === window })?.popover,
                  let inside = next.contentViewController?.view.window else { return (window, popover) }
            (window, popover) = (inside, next)
        }
    }

    private static func anchor(in window: NSWindow) -> StudioFocusBoundary.Anchor? { anchors.allObjects.first { $0.window === window } }
}

@MainActor enum StudioFront {
    static var claim: () -> Void = CommandLine.arguments.contains("--preview") ? {} : { NSApp.activate(ignoringOtherApps: true) }
    private static var monitor: Any?

    fileprivate static func install() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { event in
            nonisolated(unsafe) let press = event
            MainActor.assumeIsolated { pressed(press) }
            return event
        }
    }

    static func take() { if !NSApp.isActive { claim() } }

    private static func pressed(_ event: NSEvent) {
        guard !NSApp.isActive, !event.modifierFlags.contains(.command), let window = event.window, window.canBecomeKey,
              window.contentView?.superview?.hitTest(event.locationInWindow)?.shouldDelayWindowOrdering(for: event) == true else { return }
        claim()
        window.makeKeyAndOrderFront(nil)
    }
}

struct StudioFocusBoundary: NSViewRepresentable {
    let onEscape: () -> Bool

    final class Anchor: NSView {
        var onEscape: (() -> Bool)?
        private var mouse: Any?
        override var acceptsFirstResponder: Bool { true }
        override var canBecomeKeyView: Bool { false }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func cancelOperation(_ sender: Any?) { _ = onEscape?() }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            StudioEscape.install()
            StudioEscape.anchors.add(self)
            NotificationCenter.default.removeObserver(self)
            if let mouse { NSEvent.removeMonitor(mouse); self.mouse=nil }
            guard let window else { return }
            window.initialFirstResponder=self
            NotificationCenter.default.addObserver(self,selector:#selector(activated),
                name:NSWindow.didBecomeKeyNotification,object:window)
            if window.isKeyWindow { activated() }
            mouse=NSEvent.addLocalMonitorForEvents(matching:[.leftMouseDown,.rightMouseDown,.otherMouseDown]) { [weak self] event in
                guard let self, let window=self.window, event.window === window,
                      let editor=window.firstResponder as? NSTextView, editor.isEditable else { return event }
                // Use the full field bounds for a shared AppKit field editor.
                let field=editor.isFieldEditor ? editor.delegate as? NSTextField : nil
                let view:NSView=field ?? editor
                // A non-clipping view's visibleRect can span the whole window.
                if !view.bounds.intersection(view.visibleRect).contains(view.convert(event.locationInWindow,from:nil)) {
                    window.makeFirstResponder(self)
                }
                return event
            }
        }

        @objc private func activated() {
            guard let window else { return }
            if window.firstResponder is NSTextView || window.firstResponder === window || window.firstResponder == nil {
                window.makeFirstResponder(self)
            }
        }

        deinit { if let mouse { NSEvent.removeMonitor(mouse) } }
    }
    func makeNSView(context: Context) -> Anchor { Anchor() }
    func updateNSView(_ anchor: Anchor, context: Context) { anchor.onEscape=onEscape }
}
