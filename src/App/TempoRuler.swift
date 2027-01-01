import SwiftUI
import StudioKit

struct TempoRangeRows: View, SettingsPane {
    @ObservedObject var lib: Library
    @AppStorage(TempoRange.low) private var low = 0
    @AppStorage(TempoRange.high) private var high = 0
    @State private var counts = [Int: Int]()
    @State private var at: Int?

    private var range: ClosedRange<Int> { low == 0 || high == 0 ? TempoRange.usual : TempoRange.current }
    private var own: Bool { low != 0 && high != 0 && TempoRange.own }

    var body: some View {
        let range = range, usual = TempoRange.usual, follows = TempoRange.rekordbox == nil ? "Standard" : "Rekordbox"
        HStack(spacing: 14) {
            heading("BPM range").padding(.bottom, -5)
            Spacer()
            StudioSegments(label: "BPM range", values: [false, true], value: Binding(get: { own }, set: { $0 ? keep(range) : follow() }), hoverFill: SettingsView.hoverFill) {
                $0 ? "Custom" : follows
            } spoken: {
                $0 ? "Custom" : "\(follows) \(usual.lowerBound) to \(usual.upperBound)"
            }
        }.frame(minHeight: 30)
        TempoRuler(low: Double(range.lowerBound), high: Double(range.upperBound), counts: counts, at: $at) { keep($0) }
            .animation(.linear(duration: 0.12), value: own)
            .padding(.top, 6)
            .onChange(of: lib.history.count, initial: true) { counts = lib.allIDs.reduce(into: [:]) { if let bpm = lib.tracks[$1]?.bpm, bpm > 0 { $0[Int(bpm.rounded()), default: 0] += 1 } } }
        note(said(range)).monospacedDigit()
    }

    private func keep(_ next: ClosedRange<Int>) { (low, high) = (next.lowerBound, next.upperBound) }
    private func follow() {
        UserDefaults.standard.removeObject(forKey: TempoRange.low)
        UserDefaults.standard.removeObject(forKey: TempoRange.high)
    }
    private func said(_ range: ClosedRange<Int>) -> String {
        if let at {
            let next = Int(TempoRange.counted(Double(at), in: range).rounded())
            return next != at ? "\(at) → \(next) BPM" : range.contains(at) ? "\(at) BPM unchanged" : "\(at) BPM unchanged · outside range"
        }
        var (double, half, stay) = (0, 0, 0)
        for (bpm, count) in counts where !range.contains(bpm) {
            let next = TempoRange.counted(Double(bpm), in: range)
            if next > Double(bpm) { double += count } else if next < Double(bpm) { half += count } else { stay += count }
        }
        guard double + half + stay > 0 else { return "No tracks outside range" }
        let parts = [double > 0 ? "\(double.formatted()) doubled" : nil, half > 0 ? "\(half.formatted()) halved" : nil, stay > 0 ? "\(stay.formatted()) unchanged" : nil].compactMap { $0 }
        return trackCount(double + half + stay) + " outside range · next analysis: " + parts.joined(separator: ", ")
    }
}

struct TempoRuler: View, Animatable {
    var low, high: Double
    let counts: [Int: Int]
    @Binding var at: Int?
    let set: (ClosedRange<Int>) -> Void
    @State private var grip: (top: Bool, from: Int)?
    @State private var near: Bool?
    @GestureState private var held = false
    private static let side: CGFloat = 20, cap: CGFloat = 22, bars: CGFloat = 58, feet: CGFloat = 20, step = 2
    static let height = cap + 8 + bars + feet

    var animatableData: AnimatablePair<Double, Double> {
        get { AnimatablePair(low, high) }
        set { (low, high) = (newValue.first, newValue.second) }
    }
    private var ends: (Int, Int) { (Int(low.rounded()), Int(high.rounded())) }

    private static func scale(_ width: CGFloat) -> CGFloat { (width - 2 * side) / CGFloat(TempoRange.limits.count - 1) }
    private static func x(_ bpm: Double, _ width: CGFloat) -> CGFloat { side + CGFloat(bpm - Double(TempoRange.limits.lowerBound)) * scale(width) }

    var body: some View {
        GeometryReader { area in
            let width = area.size.width
            ZStack(alignment: .topLeading) {
                Canvas { g, size in draw(&g, size) }.accessibilityHidden(true)
                handle(false, width)
                handle(true, width)
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                guard grip == nil else { return }
                if case .active(let point) = phase {
                    near = closest(point.x, width)
                    let bpm = TempoRange.limits.lowerBound + Int(((point.x - Self.side) / Self.scale(width)).rounded())
                    at = near == nil && TempoRange.limits.contains(bpm) && point.y > Self.cap + 4 ? bpm : nil
                } else { (near, at) = (nil, nil) }
            }
            .onTapGesture(count: 2) { point in
                guard let top = closest(point.x, width) else { return }
                move(top, to: top ? TempoRange.usual.upperBound : TempoRange.usual.lowerBound)
            }
            .simultaneousGesture(DragGesture(minimumDistance: 1).updating($held) { _, now, _ in now = true }.onChanged { event in
                guard let own = grip ?? closest(event.startLocation.x, width).map({ ($0, $0 ? ends.1 : ends.0) }) else { return }
                (grip, near, at) = (own, own.top, nil)
                move(own.top, to: own.from + Int((event.translation.width / Self.scale(width)).rounded()))
            })
            .onChange(of: held) { if !held { (grip, near) = (nil, nil) } }
        }
        .frame(height: Self.height)
        .accessibilityElement(children: .contain).accessibilityLabel("BPM range")
    }

    private func closest(_ x: CGFloat, _ width: CGFloat) -> Bool? {
        let gaps = (abs(x - Self.x(low, width)), abs(x - Self.x(high, width)))
        return min(gaps.0, gaps.1) > 24 ? nil : gaps.1 < gaps.0
    }
    private func move(_ top: Bool, to bpm: Int) {
        let (low, high) = ends, limits = TempoRange.limits, least = TempoRange.least
        let next = top ? low...min(limits.upperBound, max(low + least, bpm)) : max(limits.lowerBound, min(high - least, bpm))...high
        if next != low...high { set(next) }
    }

    private func handle(_ top: Bool, _ width: CGFloat) -> some View {
        let bpm = top ? ends.1 : ends.0, on = grip?.top == top, warm = near == top, shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        return Text("\(bpm)").font(.system(size: 12.5, weight: .semibold)).monospacedDigit().foregroundStyle(on ? .black : StudioInk.ink)
            .frame(width: 40, height: Self.cap)
            .background(shape.fill(on ? StudioInk.ink : warm ? SettingsView.hoverFill : .black)).overlay(shape.strokeBorder(StudioInk.ink, lineWidth: 1.25))
            .focusable(interactions: .activate)
            .onKeyPress(keys: [.leftArrow, .rightArrow], phases: [.down, .repeat]) { press in
                move(top, to: bpm + (press.key == .leftArrow ? -1 : 1) * (press.modifiers.contains(.shift) ? 10 : 1))
                return .handled
            }
            .position(x: Self.x(top ? high : low, width) + (top ? 1 : -1) * max(0, (44 - Self.x(high, width) + Self.x(low, width)) / 2), y: Self.cap / 2)
            .accessibilityElement(children: .ignore).accessibilityLabel(top ? "Upper BPM limit" : "Lower BPM limit").accessibilityValue("\(bpm)")
            .accessibilityAdjustableAction { move(top, to: bpm + ($0 == .increment ? 1 : -1)) }
    }

    private func draw(_ g: inout GraphicsContext, _ size: CGSize) {
        let foot = Self.cap + 8 + Self.bars, unit = Self.scale(size.width), left = Self.x(low, size.width), right = Self.x(high, size.width), limits = TempoRange.limits
        func line(_ from: CGPoint, _ to: CGPoint, _ color: Color, _ width: CGFloat = 1) {
            g.stroke(Path { $0.move(to: from); $0.addLine(to: to) }, with: .color(color), lineWidth: width)
        }
        g.fill(Path(CGRect(x: left, y: Self.cap / 2, width: right - left, height: foot - Self.cap / 2)), with: .color(.white.opacity(0.06)))
        let bins = stride(from: limits.lowerBound, through: limits.upperBound, by: Self.step).map { from in (from, (from..<from + Self.step).reduce(0) { $0 + (counts[$1] ?? 0) }) }
        let most = Double(bins.map(\.1).max() ?? 0)
        for (from, count) in bins where count > 0 {
            let tall = max(1.5, Self.bars * CGFloat((Double(count) / most).squareRoot())), middle = Double(from) + Double(Self.step - 1) / 2, inside = middle >= low - 0.5 && middle <= high + 0.5
            let bar = CGRect(x: Self.x(middle, size.width) - unit * CGFloat(Self.step) / 2 + 0.75, y: foot - tall, width: unit * CGFloat(Self.step) - 1.5, height: tall)
            g.fill(Path(bar), with: .color(inside ? StudioInk.second : Color(white: 0.3)))
        }
        line(CGPoint(x: Self.side, y: foot + 0.5), CGPoint(x: size.width - Self.side, y: foot + 0.5), StudioInk.edge)
        for bpm in stride(from: 60, through: 240, by: 20) {
            let x = Self.x(Double(bpm), size.width), inside = Double(bpm) >= low && Double(bpm) <= high
            line(CGPoint(x: x, y: foot + 1), CGPoint(x: x, y: foot + 5), StudioInk.edge)
            g.draw(Text("\(bpm)").font(.system(size: 11)).monospacedDigit().foregroundColor(inside ? StudioInk.second : StudioInk.quiet), at: CGPoint(x: x, y: foot + 13))
        }
        line(CGPoint(x: left, y: Self.cap / 2), CGPoint(x: right, y: Self.cap / 2), StudioInk.ink, 1.25)
        for x in [left, right] { line(CGPoint(x: x, y: Self.cap), CGPoint(x: x, y: foot), StudioInk.ink, 1.25) }
        guard let at else { return }
        let next = TempoRange.counted(Double(at), in: ends.0...ends.1)
        for (bpm, ink) in [(Double(at), StudioInk.quiet), (next, StudioInk.ink)] {
            let x = Self.x(bpm, size.width)
            g.stroke(Path { $0.move(to: CGPoint(x: x, y: Self.cap + 4)); $0.addLine(to: CGPoint(x: x, y: foot)) }, with: .color(ink), style: StrokeStyle(lineWidth: 1.25, dash: bpm == next ? [] : [3, 3]))
        }
    }
}
