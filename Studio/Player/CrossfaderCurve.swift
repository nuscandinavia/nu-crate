import SwiftUI

enum CrossCurve {
    static let key = "studio.crossfaderCurve"
    static let standard = 0.5
    static var saved: Double { UserDefaults.standard.object(forKey: key) as? Double ?? standard }
    static func name(_ value: Double) -> String {
        value == standard ? "Standard" : "\(Int((abs(value - standard) * 200).rounded()))% " + (value < standard ? "soft" : "sharp")
    }
}

struct CrossfaderCurve: View {
    @ObservedObject var deck: Deck
    var small = false
    @AppStorage(CrossCurve.key) private var curve = CrossCurve.standard
    @State private var grip: Double?
    @GestureState private var held = false

    var body: some View {
        let place = small ? AnyLayout(HStackLayout(spacing: 16)) : AnyLayout(VStackLayout(spacing: 8))
        place {
            GeometryReader { area in
                drawing.contentShape(Rectangle())
                    .onTapGesture(count: 2) { curve = CrossCurve.standard }
                    .simultaneousGesture(DragGesture(minimumDistance: 2).updating($held) { _, now, _ in now = true }.onChanged { event in
                        let from = grip ?? curve
                        grip = from
                        let next = min(1, max(0, from + Double(event.translation.width / area.size.width)))
                        curve = abs(next - CrossCurve.standard) < 0.02 ? CrossCurve.standard : (next * 200).rounded() / 200
                    }.onEnded { _ in grip = nil })
            }
            .frame(height: small ? 34 : 92)
            .frame(maxWidth: small ? 84 : .infinity)
            .accessibilityHidden(true)
            .onChange(of: held) { if !held { grip = nil } }
            HStack(spacing: 6) {
                Text("Soft").fixedSize().frame(minWidth: 38, alignment: .leading)
                MixerFader(value: $curve, horizontal: true, reset: CrossCurve.standard, label: "Crossfader curve", stamp: nil, detail: CrossCurve.name(curve))
                Text("Sharp").fixedSize().frame(minWidth: 38, alignment: .trailing)
            }
            .font(.system(size: 12.5, weight: .medium)).foregroundStyle(StudioInk.second)
            .frame(height: 28)
            .frame(maxWidth: small ? 232 : .infinity)
        }
    }

    private var drawing: some View {
        let shape = curve, on = deck.crossfaderEnabled, at = small ? 0.5 : (deck.crossfader + 1) / 2
        return Canvas { ink, size in
            let box = CGRect(x: 6, y: 6, width: size.width - 12, height: size.height - 12)
            func level(_ x: CGFloat, _ right: Bool) -> CGFloat {
                box.maxY - box.height * MixKernel.cross(Double((x - box.minX) / box.width) * 2 - 1, right: right, curve: shape)
            }
            ink.stroke(Path { path in
                path.move(to: CGPoint(x: box.minX, y: box.maxY))
                path.addLine(to: CGPoint(x: box.maxX, y: box.maxY))
            }, with: .color(StudioInk.edge))
            for right in [false, true] {
                var line = Path()
                for step in 0...Int(box.width * 2) {
                    let x = box.minX + CGFloat(step) / 2, point = CGPoint(x: x, y: level(x, right))
                    if step == 0 { line.move(to: point) } else { line.addLine(to: point) }
                }
                var under = line
                under.addLine(to: CGPoint(x: box.maxX, y: box.maxY))
                under.addLine(to: CGPoint(x: box.minX, y: box.maxY))
                ink.fill(under, with: .color(.white.opacity(on ? 0.09 : 0.05)))
                ink.stroke(line, with: .color(on ? StudioInk.ink : StudioInk.quiet), style: StrokeStyle(lineWidth: 1.5, lineJoin: .round))
            }
            guard on else { return }
            let x = box.minX + box.width * at
            ink.stroke(Path { path in
                path.move(to: CGPoint(x: x, y: box.minY - 4))
                path.addLine(to: CGPoint(x: x, y: box.maxY + 4))
            }, with: .color(StudioInk.second))
            for right in [false, true] {
                let spot = CGRect(x: x - 3, y: level(x, right) - 3, width: 6, height: 6)
                ink.fill(Path(ellipseIn: spot.insetBy(dx: -1.5, dy: -1.5)), with: .color(.black))
                ink.fill(Path(ellipseIn: spot), with: .color(StudioInk.ink))
            }
        }
    }
}

struct CrossfaderCurvePanel: View {
    let deck: Deck
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Crossfader curve").font(StudioInk.title(16)).accessibilityAddTraits(.isHeader)
            CrossfaderCurve(deck: deck)
        }
        .deckPanel(300)
    }
}

extension View {
    func curveOnRightClick(_ deck: Deck) -> some View { modifier(CurveOnRightClick(deck: deck)) }
}

private struct CurveOnRightClick: ViewModifier {
    let deck: Deck
    @State private var open = false
    func body(content: Content) -> some View {
        content.background(RightClick { open = true })
            .accessibilityAction(named: "Crossfader curve") { open = true }
            .popover(isPresented: $open, arrowEdge: .bottom) { CrossfaderCurvePanel(deck: deck).studioFocusBoundary { open = false } }
    }
}

struct RightClick: NSViewRepresentable {
    let action: () -> Void

    final class Area: NSView {
        var action: (() -> Void)?
        private var mouse: Any?
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let mouse { NSEvent.removeMonitor(mouse); self.mouse = nil }
            guard window != nil else { return }
            mouse = NSEvent.addLocalMonitorForEvents(matching: [.rightMouseDown, .leftMouseDown]) { [weak self] event in
                guard let self, event.type == .rightMouseDown || event.modifierFlags.contains(.control), event.window === self.window,
                      self.window?.attachedSheet == nil, self.bounds.contains(self.convert(event.locationInWindow, from: nil)) else { return event }
                self.action?()
                return nil
            }
        }
        deinit { if let mouse { NSEvent.removeMonitor(mouse) } }
    }
    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) { view.action = action }
}
