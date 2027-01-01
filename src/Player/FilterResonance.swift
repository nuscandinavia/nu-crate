import SwiftUI

enum FilterPeak {
    static let key = "studio.filterResonance"
    static let standard = 0.0
    static var saved: Double {
        let value = UserDefaults.standard.double(forKey: key)
        return value.isFinite ? min(1, max(0, value)) : standard
    }
    static func save(_ value: Double) { UserDefaults.standard.set(min(1, max(0, (value * 100).rounded() / 100)), forKey: key) }
    static func name(_ value: Double) -> String { value == standard ? "Off" : "\(Int((value * 100).rounded()))%" }
    static func lift(_ value: Double) -> Double {
        (0...48).map { MixKernel.filterLevel(-0.5, resonance: value, at: 1067 * pow(2, Double($0 - 24) / 24)) }.max() ?? 0
    }
}

struct FilterResonance: View {
    @ObservedObject var deck: Deck
    var small = false
    @AppStorage(FilterPeak.key) private var peak = FilterPeak.standard
    @State private var grip: Double?
    @GestureState private var held = false

    var body: some View {
        let place = small ? AnyLayout(HStackLayout(spacing: 16)) : AnyLayout(VStackLayout(spacing: 8))
        place {
            GeometryReader { area in
                ResonanceShape(knob: deck.filter, peak: peak).contentShape(Rectangle())
                    .onTapGesture(count: 2) { FilterPeak.save(FilterPeak.standard) }
                    .simultaneousGesture(DragGesture(minimumDistance: 2).updating($held) { _, now, _ in now = true }.onChanged { event in
                        let from = grip ?? peak
                        grip = from
                        FilterPeak.save(from - Double(event.translation.height / area.size.height))
                    }.onEnded { _ in grip = nil })
            }
            .frame(height: small ? 34 : 92)
            .frame(maxWidth: small ? 84 : .infinity)
            .accessibilityHidden(true)
            .onChange(of: held) { if !held { grip = nil } }
            HStack(spacing: 6) {
                Text("Soft").fixedSize().frame(minWidth: 38, alignment: .leading)
                MixerFader(value: Binding(get: { peak }, set: FilterPeak.save), horizontal: true, reset: FilterPeak.standard, label: "Filter resonance", stamp: nil, detail: FilterPeak.name(peak))
                Text("Sharp").fixedSize().frame(minWidth: 38, alignment: .trailing)
            }
            .font(.system(size: 12.5, weight: .medium)).foregroundStyle(StudioInk.second)
            .frame(height: 28)
            .frame(maxWidth: small ? 232 : .infinity)
        }
    }
}

struct ResonanceShape: View {
    static let low = 20.0, high = 20_000.0, top = 15.0, floor = -30.0
    let knob, peak: Double

    var body: some View {
        let on = knob != 0, turned = on ? knob : -0.5, sharp = peak
        Canvas { ink, size in
            let box = CGRect(x: 6, y: 4, width: size.width - 12, height: size.height - 8)
            func y(_ decibels: Double) -> CGFloat { box.minY + box.height * (Self.top - max(Self.floor, decibels)) / (Self.top - Self.floor) }
            ink.fill(Path(CGRect(x: box.minX, y: y(0), width: box.width, height: 1)), with: .color(StudioInk.edge))
            var line = Path()
            for step in 0...Int(box.width * 2) {
                let part = Double(step) / Double(Int(box.width * 2)), hertz = Self.low * pow(Self.high / Self.low, part)
                let point = CGPoint(x: box.minX + box.width * part, y: y(MixKernel.filterLevel(turned, resonance: sharp, at: hertz)))
                if step == 0 { line.move(to: point) } else { line.addLine(to: point) }
            }
            var under = line
            under.addLine(to: CGPoint(x: box.maxX, y: box.maxY))
            under.addLine(to: CGPoint(x: box.minX, y: box.maxY))
            ink.fill(under, with: .color(.white.opacity(on ? 0.13 : 0.07)))
            ink.stroke(line, with: .color(on ? StudioInk.ink : StudioInk.second), style: StrokeStyle(lineWidth: 1.5, lineJoin: .round))
        }
    }
}

struct FilterResonancePanel: View {
    let deck: Deck
    @AppStorage(FilterPeak.key) private var peak = FilterPeak.standard
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Filter resonance").font(StudioInk.title(16)).accessibilityAddTraits(.isHeader)
                Spacer()
                Text(FilterPeak.name(peak)).font(.system(size: 12.5, weight: .medium).monospacedDigit()).foregroundStyle(StudioInk.second)
            }
            FilterResonance(deck: deck)
        }
        .deckPanel(300)
    }
}

extension View {
    func resonanceOnRightClick(_ deck: Deck) -> some View { modifier(ResonanceOnRightClick(deck: deck)) }
}

private struct ResonanceOnRightClick: ViewModifier {
    let deck: Deck
    @State private var open = false
    func body(content: Content) -> some View {
        content.background(RightClick { open = true })
            .accessibilityAction(named: "Filter resonance") { open = true }
            .popover(isPresented: $open, arrowEdge: .bottom) { FilterResonancePanel(deck: deck).studioFocusBoundary { open = false } }
    }
}
