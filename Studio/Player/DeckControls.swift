import SwiftUI

struct MemoryMark: Shape {
    func path(in area: CGRect) -> Path {
        Path(DeckPaint.marker(area.midX, area.minY, area.width, area.width * DeckPaint.markerRatio))
    }
    static func icon(_ width: CGFloat) -> some View {
        MemoryMark().frame(width: width, height: width * DeckPaint.markerRatio)
    }
}

struct DeckToggle: View, Equatable {
    enum Weight { case role, setting }
    let label: String
    var icon: String?
    var name: String?
    let on: Bool
    var value: String?
    let help: String
    let weight: Weight
    let compact: Bool
    var tight = false
    let action: () -> Void
    @State private var hovering = false
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.label == b.label && a.icon == b.icon && a.on == b.on && a.value == b.value && a.help == b.help &&
            a.compact == b.compact && a.tight == b.tight
    }
    private var height: CGFloat { compact ? 25 : 32 }
    private var ink: Color {
        guard on else { return weight == .role ? StudioInk.second : StudioInk.quiet }
        return weight == .role ? .black : StudioInk.ink
    }
    private var fill: Color {
        on && weight == .role ? StudioInk.ink : hovering ? StudioInk.hover : .clear
    }
    private var lit: Bool { on && weight == .setting }
    private var width: CGFloat { weight == .role ? height : compact ? tight ? 29 : 34 : tight ? 34 : 48 }
    var body: some View {
        Button(action: action) {
            Group {
                if let icon { Image(systemName: icon).font(.system(size: compact ? 10.5 : 12, weight: .semibold)) }
                else { Text(label) }
            }
            .font(.system(size: compact ? 12 : 13, weight: lit ? .semibold : .medium))
            .padding(.horizontal, weight == .role ? (tight ? compact ? 6 : 9 : compact ? 9 : 14) : 0)
            .frame(minWidth: width).frame(height: height).fixedSize()
            .foregroundStyle(ink)
            .background(Capsule(style:.circular).fill(fill))
            .overlay(Capsule(style:.circular).strokeBorder(lit ? StudioInk.ink : on ? .clear : StudioInk.edge, lineWidth: lit ? 1.5 : 1))
            .contentShape([.interaction, .focusEffect], Capsule(style:.circular))
        }
        .onHover { hovering = $0 }
        .help(help)
        .accessibilityLabel(name ?? label)
        .accessibilityValue(value ?? (on ? "On" : "Off"))
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

struct LoopBox: View, Equatable {
    let deck: Deck
    let beats: Double
    let size: LoopSize
    let active: Bool
    let compact: Bool
    let keys: [String]
    let activate: () -> Void
    @State private var hovering = false
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.deck === b.deck && a.beats == b.beats && a.size == b.size && a.active == b.active && a.compact == b.compact && a.keys == b.keys
    }
    private var length: String { size.short }
    private var spoken: String { size.long }

    var body: some View {
        HStack(spacing: compact ? 0 : 2) {
            arrow("chevron.left", "Halve loop", keys[0], 0.5, !deck.resizes(0.5))
            Button {
                activate()
                deck.toggleLoop()
            } label: {
                Text(length).font(.system(size: length.count > 4 ? 11 : compact ? 13 : 14, weight: .semibold).monospacedDigit())
                    .fixedSize()
                    .frame(width: compact ? 36 : 46, height: compact ? 25 : 32)
                    .foregroundStyle(active ? Color.black : hovering ? StudioInk.ink : StudioInk.second)
                    .background(RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(active ? StudioInk.ink : hovering ? StudioInk.hover : .clear))
                    .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(active ? .clear : StudioInk.edge))
                    .contentShape(Rectangle())
                    .contentShape(.focusEffect, RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
            .onHover { hovering = $0 }
            .help((active ? "Exit loop" : "Start a loop · Length in beats") + keys[1])
            .accessibilityLabel("Loop")
            .accessibilityValue(spoken + (active ? ", on" : ", off"))
            .accessibilityAddTraits(active ? .isSelected : [])
            arrow("chevron.right", "Double loop", keys[2], 2, !deck.resizes(2))
        }
    }

    private func arrow(_ icon: String, _ label: String, _ key: String, _ factor: Double, _ limit: Bool) -> some View {
        Button {
            activate()
            deck.resizeLoop(factor)
        } label: {
            Image(systemName: icon).font(.system(size: compact ? 10.5 : 12, weight: .semibold))
                .frame(width: compact ? 19 : 24, height: compact ? 25 : 32)
                .foregroundStyle(limit ? Color.white.opacity(0.2) : StudioInk.second)
                .contentShape(Rectangle())
        }
        .disabled(limit)
        .help(label + key)
        .accessibilityLabel(label)
        .accessibilityValue(spoken)
    }
}

struct TempoSlider: View, Equatable {
    let deck: Deck
    let rate, bpm: Double
    let loaded, synced: Bool
    let activate: () -> Void
    @State private var open = false
    @AppStorage(Deck.tempoRangeKey) private var percent = 10
    @AppStorage(Deck.tempoSnapKey) private var snap = true

    private var range: Double { Double(Deck.tempoRange(percent)) / 100 }
    private var whole: Double? { snap && bpm > 0 ? bpm : nil }
    private var reach: ClosedRange<Double> { TempoTrack.reach(from: rate - 1, range: range) }
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.deck === b.deck && a.rate == b.rate && a.bpm == b.bpm && a.loaded == b.loaded && a.synced == b.synced
    }
    static func label(_ rate: Double) -> String {
        if rate == 1 { return "0.0%" }
        return String(format: "%@%.1f%%", rate < 1 ? "−" : "+", abs(rate - 1) * 100)
    }
    private var hint: String {
        let more = " · Right-click for tempo, range, tempo snap and NU PITCH"
        return (synced ? "Moves the linked decks together · " : "") + "Shift for fine steps · Double-click to reset" + more
    }

    private func slide(_ next: Double) {
        guard let whole else { return deck.setTempo(next) }
        let near = MixKernel.wholeTempo(whole, from: rate, to: next, within: 1 + reach.lowerBound...1 + reach.upperBound)
        deck.setTempo(near == rate && next != rate ? MixKernel.nextTempo(whole, from: rate, up: next > rate) : near)
    }

    var body: some View {
        TempoTrack(shift: rate - 1, range: range, live: loaded, bpm: whole) {
            deck.setTempo(1 + $0)
        } reset: {
            deck.resetPitch()
        } activate: {
            activate()
        } menu: {
            activate()
            open.toggle()
        }
        .frame(width: 24)
        .opacity(loaded ? 1 : 0.4)
        .accessibilityRepresentation {
            Slider(value: Binding(get: { (rate - 1) * 100 }, set: { if loaded { slide(1 + $0 / 100) } }),
                   in: reach.lowerBound * 100...reach.upperBound * 100, step: 0.1) {
                Text("Deck \(deck.number) tempo")
            }
            .accessibilityValue(Self.label(rate) + (synced ? ", linked" : ""))
            .accessibilityAction(named: "Reset") { deck.resetPitch() }
            .accessibilityAction(named: "Tempo and NU PITCH") { open = true }
            .disabled(!loaded)
        }
        .help(hint)
        .popover(isPresented: $open, arrowEdge: deck.number.isMultiple(of: 2) ? .leading : .trailing) {
            TempoPanel(deck: deck).studioFocusBoundary { open = false }
        }
    }
}

struct TempoTrack: NSViewRepresentable {
    let shift, range: Double
    let live: Bool
    var bpm: Double? = nil
    let set: (Double) -> Void
    let reset: () -> Void
    let activate: () -> Void
    let menu: () -> Void
    static func reach(from shift: Double, range: Double) -> ClosedRange<Double> { min(-range, shift)...max(range, shift) }
    func makeNSView(context: Context) -> TempoFader { TempoFader() }
    func updateNSView(_ view: TempoFader, context: Context) { view.show(self) }
}

@MainActor final class TempoFader: NSView {
    private let rail = CALayer(), fill = CALayer(), center = CALayer(), rim = CALayer(), cap = CALayer(), stamp = CATextLayer()
    private static let digits = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .semibold)
    private static let marks = NSFont.monospacedDigitSystemFont(ofSize: 9.5, weight: .medium)
    private let ends = [CATextLayer(), CATextLayer()]
    private var input: TempoTrack?
    private var shift = 0.0, raw = 0.0, last = 0.0
    private var dragging = false, hovering = false, slow = false
    private var printed = 0
    private var travel: Double { max(1, (bounds.height - 34) / 2) }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        for part in [rail, fill, center] + ends + [rim, cap, stamp] { layer?.addSublayer(part) }
        rail.cornerRadius = 6
        fill.backgroundColor = CGColor(gray: 0.16, alpha: 1)
        center.backgroundColor = CGColor(gray: 0.3, alpha: 1)
        rim.backgroundColor = .black
        rim.cornerCurve = .continuous
        cap.cornerCurve = .continuous
        cap.borderColor = CGColor(gray: 0.38, alpha: 1)
        for end in ends {
            end.font = Self.marks
            end.fontSize = 9.5
            end.alignmentMode = .center
            end.foregroundColor = CGColor(gray: 0.59, alpha: 1)
        }
        stamp.font = Self.digits
        stamp.fontSize = 10.5
        stamp.alignmentMode = .center
        stamp.foregroundColor = .black
        stamp.isHidden = true
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }
    required init?(coder: NSCoder) { fatalError() }

    func show(_ next: TempoTrack) {
        input = next
        shift = next.shift
        place()
    }
    override func layout() {
        super.layout()
        place()
    }
    private func place() {
        guard let input else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let x = bounds.midX, y = bounds.midY
        let at = -min(1, max(-1, shift / input.range)) * travel
        rail.frame = CGRect(x: x - 6, y: y - travel - 6, width: 12, height: travel * 2 + 12)
        rail.backgroundColor = CGColor(gray: input.live ? 0.07 : 0.05, alpha: 1)
        center.frame = CGRect(x: x - 6, y: y - 0.5, width: 12, height: 1)
        let percent = Int((input.range * 100).rounded()), scale = window?.backingScaleFactor ?? 2
        for (end, sign) in zip(ends, ["−", "+"]) where printed != percent || end.contentsScale != scale {
            end.string = sign + String(percent)
            end.contentsScale = scale
        }
        printed = percent
        ends[0].frame = CGRect(x: x - 12, y: bounds.maxY - 10, width: 24, height: 12)
        ends[1].frame = CGRect(x: x - 12, y: -2, width: 24, height: 12)
        fill.frame = CGRect(x: x - 6, y: y + min(0, at), width: 12, height: abs(at))
        let text = label(input)
        let wide = dragging ? ceil((text as NSString).size(withAttributes: [.font: Self.digits]).width) + 10 : 22
        let size = CGSize(width: max(22, wide), height: dragging ? 16 : 7)
        cap.bounds = CGRect(origin: .zero, size: size)
        cap.position = CGPoint(x: x, y: y + at)
        cap.cornerRadius = dragging ? 8 : 3.5
        cap.backgroundColor = CGColor(gray: !input.live ? 0 : dragging || hovering ? 1 : 0.92, alpha: 1)
        cap.borderWidth = input.live ? 0 : 1
        rim.bounds = cap.bounds.insetBy(dx: -1.5, dy: -1.5)
        rim.position = cap.position
        rim.cornerRadius = cap.cornerRadius + 1.5
        stamp.isHidden = !dragging
        if dragging {
            stamp.string = text
            stamp.contentsScale = window?.backingScaleFactor ?? 2
            stamp.frame = CGRect(x: x - size.width / 2, y: y + at - 6.5, width: size.width, height: 13)
        }
        CATransaction.commit()
    }

    private func label(_ input: TempoTrack) -> String {
        guard let bpm = input.bpm else {
            return String(format: "%@%.1f", shift < 0 ? "−" : shift > 0 ? "+" : "", abs(shift) * 100)
        }
        let tempo = bpm * (1 + shift)
        return String(format: abs(tempo - tempo.rounded()) < 0.005 ? "%.0f" : "%.2f", tempo)
    }

    override func mouseDown(with event: NSEvent) {
        guard let input else { return }
        if event.modifierFlags.contains(.control) { rightMouseDown(with: event); return }
        window?.makeFirstResponder(nil)
        input.activate()
        if event.clickCount == 2 { input.reset() }
        guard input.live else { return }
        dragging = true
        slow = event.modifierFlags.contains(.shift)
        raw = event.clickCount == 2 ? 0 : shift
        last = event.locationInWindow.y
        place()
    }
    override func rightMouseDown(with event: NSEvent) {
        guard !dragging else { return }
        window?.makeFirstResponder(nil)
        input?.menu()
    }
    override func mouseDragged(with event: NSEvent) {
        guard dragging, let input, input.live else { return }
        let fine = event.modifierFlags.contains(.shift), y = event.locationInWindow.y
        if fine != slow { (slow, raw) = (fine, shift) }
        let reach = TempoTrack.reach(from: raw, range: input.range)
        let next = min(reach.upperBound, max(reach.lowerBound, raw + (last - y) / travel * input.range * (fine ? 0.1 : 1)))
        last = y
        guard next != raw else { return }
        raw = next
        var value = (raw * 10_000).rounded() / 10_000
        if !fine {
            if let bpm = input.bpm {
                value = MixKernel.wholeTempo(bpm, from: 1 + shift, to: 1 + raw, within: 1 + reach.lowerBound...1 + reach.upperBound) - 1
            } else if abs(raw) < input.range * 0.015 { value = 0 }
        }
        guard abs(value - shift) > 1e-9 else { return }
        shift = value
        place()
        if !fine, let bpm = input.bpm, window?.isKeyWindow == true, travel / (bpm * input.range) >= 3 {
            NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
        }
        input.set(value)
    }
    override func mouseUp(with event: NSEvent) {
        dragging = false
        place()
    }
    override func mouseEntered(with event: NSEvent) { hovering = true; place() }
    override func mouseExited(with event: NSEvent) { hovering = false; place() }
    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current, !context.isDrawingToScreen else { return }
        layer?.sublayers?.forEach { part in
            context.cgContext.saveGState()
            context.cgContext.translateBy(x: part.frame.minX, y: part.frame.minY)
            part.render(in: context.cgContext)
            context.cgContext.restoreGState()
        }
    }
}
