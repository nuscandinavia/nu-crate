import AppKit
import Combine
import SwiftUI

struct Readout: View {
    let size: CGFloat
    let ink: Color
    let text: String
    let feed: AnyPublisher<String, Never>
    let reshaped: () -> Void
    static func shape(_ text: String) -> String { String(text.map { $0.isNumber ? "0" : $0 }) }
    var body: some View {
        Text(Self.shape(text)).font(.system(size: size, weight: .medium).monospacedDigit()).hidden()
            .overlay(ReadoutDigits(size: size, ink: NSColor(ink), text: text, feed: feed, reshaped: reshaped).allowsHitTesting(false))
    }
}

private struct ReadoutDigits: NSViewRepresentable {
    let size: CGFloat
    let ink: NSColor
    let text: String
    let feed: AnyPublisher<String, Never>
    let reshaped: () -> Void
    func makeNSView(context: Context) -> ReadoutView { ReadoutView() }
    func updateNSView(_ view: ReadoutView, context: Context) {
        view.style(NSFont.monospacedDigitSystemFont(ofSize: size, weight: .medium), ink)
        view.text = text
        view.follow(feed, reshaped)
    }
    static func dismantleNSView(_ view: ReadoutView, coordinator: ()) { view.follow(nil) {} }
}

final class ReadoutView: NSView {
    private var font = NSFont.systemFont(ofSize: 13), ink = NSColor.white
    private var link: AnyCancellable?
    var text = "" { didSet { if text != oldValue { needsDisplay = true } } }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { nil }
    func style(_ font: NSFont, _ ink: NSColor) {
        guard font != self.font || ink != self.ink else { return }
        (self.font, self.ink) = (font, ink)
        needsDisplay = true
    }
    func follow(_ feed: AnyPublisher<String, Never>?, _ reshaped: @escaping () -> Void) {
        link = feed?.sink { [weak self] next in
            guard let self, next != text else { return }
            let wider = Readout.shape(next) != Readout.shape(text)
            text = next
            if wider { DispatchQueue.main.async(execute: reshaped) }
        }
    }
    override func draw(_ dirtyRect: NSRect) {
        NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: ink]).draw(at: .zero)
    }
}

struct Spoken: NSViewRepresentable {
    let label, help: String
    let value: () -> String
    let press: () -> Void
    final class Tile: NSView {
        var words: Spoken?
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func isAccessibilityElement() -> Bool { true }
        override func accessibilityRole() -> NSAccessibility.Role? { .button }
        override func accessibilityLabel() -> String? { words?.label }
        override func accessibilityHelp() -> String? { words?.help }
        override func accessibilityValue() -> Any? { words?.value() }
        override func accessibilityPerformPress() -> Bool {
            words?.press()
            return words != nil
        }
    }
    func makeNSView(context: Context) -> Tile { Tile() }
    func updateNSView(_ view: Tile, context: Context) { view.words = self }
}
