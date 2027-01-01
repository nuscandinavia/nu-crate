import SwiftUI
import StudioKit

struct CodexLevels: View, SettingsPane {
    static let name = "Assisted Analysis level"
    @ObservedObject var meter = CodexMeter.shared
    @AppStorage(CodexLink.key) private var on = CodexLink.used
    @AppStorage(CodexAsk.key) private var ask = CodexAsk.usual
    @State private var at: String?
    var waiting = 0
    var live = true
    let turn: (Bool) -> Bool

    private var now: String { on ? ask.rawValue : CodexStop.off }
    private var shown: CodexStop? { meter.stops.first { $0.id == at ?? now } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            LevelRuler(title: meter.costs.title, stops: meter.stops, now: now, at: $at, set: set).help(shown?.tokens ?? "").padding(.bottom, 12)
            if let shown {
                HStack(spacing: 14) {
                    Text(shown.detail).foregroundStyle(Theme.secondary)
                    Spacer(minLength: 0)
                    Text(shown.room).foregroundStyle(Theme.tertiary).monospacedDigit()
                }.font(Theme.text(13)).lineLimit(1).frame(height: 18).help(shown.tokens)
            }
            if on, live, let plan = meter.plan, let long = plan.windows.max(by: { $0.minutes < $1.minutes }) {
                CodexWeek(plan: plan, long: long, hold: meter.costs.hold, adds: shown?.adds ?? 0, line: plan.pause ?? told ?? line).padding(.top, 14)
            } else if on, let line { Text(line).font(Theme.text(13)).foregroundStyle(Theme.tertiary).frame(height: 18).padding(.top, 8) }
        }
        .onChange(of: waiting, initial: true) { meter.count(waiting: waiting) }
    }

    private var told: String? { shown.flatMap { $0.waiting.isEmpty ? nil : $0.waiting } }
    private var line: String? {
        if live, meter.plan == nil { return meter.absent ? "Plan usage unavailable" : "Reading plan usage" }
        return meter.costs.hint.isEmpty ? nil : meter.costs.hint
    }

    private func set(_ id: String) {
        guard id != now else { return }
        guard let next = CodexAsk(rawValue: id) else {
            if turn(false) { on = false }
            return
        }
        ask = next
        if on { SecondPass.shared.again() } else if turn(true) { on = true }
    }
}

struct LevelRuler: View {
    var title = ""
    let stops: [CodexStop]
    let now: String
    @Binding var at: String?
    let set: (String) -> Void
    @State private var held: CGFloat?
    @GestureState private var dragging = false
    @FocusState private var focused: Bool
    private static let side: CGFloat = 42, knob: CGFloat = 16, rise: CGFloat = 44, line: CGFloat = 78
    static let height: CGFloat = 110

    private var place: Int { stops.firstIndex { $0.id == now } ?? 0 }
    private func step(_ width: CGFloat) -> CGFloat { (width - 2 * Self.side) / CGFloat(max(1, stops.count - 1)) }
    private func x(_ n: Int, _ width: CGFloat) -> CGFloat { Self.side + CGFloat(n) * step(width) }
    private func nearest(_ x: CGFloat, _ width: CGFloat) -> Int { min(stops.count - 1, max(0, Int(((x - Self.side) / step(width)).rounded()))) }

    var body: some View {
        GeometryReader { area in
            let width = area.size.width, knob = held ?? x(place, width), lit = held.map { nearest($0, width) } ?? place
            ZStack(alignment: .topLeading) {
                Canvas { g, size in draw(&g, size, lit) }
                Rectangle().fill(StudioInk.ink).frame(width: max(0, knob - x(0, width)), height: 1.25).offset(x: x(0, width), y: Self.line - 0.6)
                handle.position(x: knob, y: Self.line)
            }
            .animation(held == nil ? .easeOut(duration: 0.14) : nil, value: knob)
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                guard held == nil else { return }
                if case .active(let point) = phase { show(stops.isEmpty ? nil : stops[nearest(point.x, width)].id) } else { show(nil) }
            }
            .simultaneousGesture(DragGesture(minimumDistance: 0).updating($dragging) { _, now, _ in now = true }.onChanged { event in
                guard !stops.isEmpty else { return }
                if held != nil || abs(event.translation.width) > 3 { held = min(x(stops.count - 1, width), max(x(0, width), event.location.x)) }
                show(stops[nearest(event.location.x, width)].id)
            }.onEnded { event in
                held = nil
                show(nil)
                focused = true
                if !stops.isEmpty, event.location.y > -20, event.location.y < Self.height + 20 { set(stops[nearest(event.location.x, width)].id) }
            })
            .onChange(of: dragging) { if !dragging { held = nil } }
        }
        .frame(height: Self.height)
        .onDisappear { at = nil }
    }

    private func show(_ id: String?) {
        let next = id == now ? nil : id
        if at != next { at = next }
    }

    private func move(_ by: Int) {
        let next = place + by
        if stops.indices.contains(next) { set(stops[next].id) }
    }

    private var handle: some View {
        let shape = Circle()
        return shape.fill(held != nil ? StudioInk.ink : .black).overlay(shape.strokeBorder(StudioInk.ink, lineWidth: 1.5)).frame(width: Self.knob, height: Self.knob)
            .overlay { if focused { shape.inset(by: -4).stroke(StudioInk.quiet, lineWidth: 1) } }
            .focusable().focusEffectDisabled().focused($focused)
            .onKeyPress(keys: [.leftArrow, .rightArrow], phases: [.down, .repeat]) { press in
                move(press.key == .leftArrow ? -1 : 1)
                return .handled
            }
            .accessibilityElement(children: .ignore).accessibilityLabel(CodexLevels.name)
            .accessibilityValue(stops.first { $0.id == now }.map { "\($0.name). \($0.spoken)" } ?? "")
            .accessibilityAdjustableAction { move($0 == .increment ? 1 : -1) }
    }

    private func draw(_ g: inout GraphicsContext, _ size: CGSize, _ lit: Int) {
        guard let last = stops.indices.last else { return }
        g.draw(Text(title).font(Theme.text(12)).foregroundColor(StudioInk.quiet), at: CGPoint(x: 0, y: 8), anchor: .leading)
        g.fill(Path(CGRect(x: x(0, size.width), y: Self.line - 0.5, width: x(last, size.width) - x(0, size.width), height: 1)), with: .color(StudioInk.edge))
        for n in stops.indices {
            let x = x(n, size.width), warm = stops[n].id == at
            g.fill(Path(ellipseIn: CGRect(x: x - 4, y: Self.line - 4, width: 8, height: 8)), with: .color(.black))
            let dot = Path(ellipseIn: CGRect(x: x - 3, y: Self.line - 3, width: 6, height: 6))
            if n <= lit { g.fill(dot, with: .color(StudioInk.ink)) } else { g.stroke(dot, with: .color(warm ? StudioInk.ink : StudioInk.quiet), lineWidth: 1.25) }
            let label = Text(stops[n].name).font(.system(size: 12.5, weight: n == lit ? .semibold : .regular)).foregroundColor(n == lit || warm ? StudioInk.ink : StudioInk.quiet)
            g.draw(label, at: CGPoint(x: x, y: Self.line + 23), anchor: .center)
            column(&g, stops[n], x, n == lit, warm)
        }
    }

    private func column(_ g: inout GraphicsContext, _ stop: CodexStop, _ x: CGFloat, _ lit: Bool, _ warm: Bool) {
        guard !stop.figure.isEmpty else { return }
        let tall = max(2, (Self.rise * stop.part).rounded()), foot = Self.line - 14, ink = lit ? StudioInk.ink : warm ? Color(white: 0.59) : Color(white: 0.3)
        g.fill(Path(roundedRect: CGRect(x: x - 14, y: foot - tall, width: 28, height: tall), cornerRadius: min(2, tall / 2)), with: .color(ink))
        let figure = Text(stop.figure).font(.system(size: 12.5, weight: lit ? .semibold : .regular).monospacedDigit()).foregroundColor(lit || warm ? StudioInk.ink : StudioInk.quiet)
        g.draw(figure, at: CGPoint(x: x, y: foot - tall - 11), anchor: .center)
    }
}
