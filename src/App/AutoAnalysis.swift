import StudioKit
import SwiftUI

@_silgen_name("nu_studio_auto_offer")
private func autoOffer(_ flags: UInt32) -> Bool

@MainActor final class AutoOffer: ObservableObject {
    static var shared = AutoOffer()
    static let key = "studio.analysis.asked"

    @Published private(set) var shown = false
    private let saved: UserDefaults
    private let ship, live: Bool

    init(saved: UserDefaults = .standard, ship: Bool = IntroGate.greets, live: Bool = !CommandLine.arguments.contains("--preview")) {
        (self.saved, self.ship, self.live) = (saved, ship, live)
    }

    func loaded(_ id: String, in lib: Library) {
        guard live, !shown, ship, !saved.bool(forKey: Self.key) else { return }
        let analyses = Analyses.shared
        let facts = [ship, saved.bool(forKey: AnalysisSettings.auto), saved.bool(forKey: Self.key), analyses.blocked([id], in: lib) == nil, analyses.untouched(id, in: lib),
                     !saved.bool(forKey: IntroGate.key) || IntroGate.shared.story != nil || lib.panel != nil, lib.units.contains(where: \.playing)]
        guard autoOffer(facts.enumerated().reduce(0) { $1.element ? $0 | 1 << UInt32($1.offset) : $0 }) else { return }
        saved.set(true, forKey: Self.key)
        shown = true
    }

    func turn(_ lib: Library) {
        shown = false
        saved.set(true, forKey: AnalysisSettings.auto)
        for unit in lib.visible where !unit.id.isEmpty { Analyses.shared.loaded(unit.id, in: lib) }
    }

    @discardableResult func leave() -> Bool {
        guard shown else { return false }
        shown = false
        return true
    }
}

struct AutoOfferOver: ViewModifier {
    let lib: Library
    @ObservedObject var offer = AutoOffer.shared
    @AppStorage(AnalysisSettings.auto) private var auto = false

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            if offer.shown, !auto {
                AutoOfferBar(turn: { offer.turn(lib) }, leave: { offer.leave() }).padding(.bottom, lib.message.isEmpty ? 16 : 64)
            }
        }.onChange(of: auto) { if auto { offer.leave() } }
    }
}

struct AutoOfferBar: View {
    let turn, leave: () -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                Text("Automatic analysis is off").font(Theme.text(13, .medium)).foregroundStyle(Theme.ink)
                Text("Analyze tracks when you add a folder or load a track without cues.").font(Theme.text(12.5)).foregroundStyle(Theme.secondary)
            }.padding(.trailing, 14)
            Button(action: turn) { Text("Turn on automatic analysis").fontWeight(.medium).outline(true) }
            Button(action: leave) { Text("Not now").outline() }
        }
        .font(Theme.text(13)).fixedSize().buttonStyle(.plain)
        .padding(.leading, 18).padding(.trailing, 14).padding(.vertical, 12)
        .background(shape.fill(.black)).overlay(shape.strokeBorder(Theme.tertiary).allowsHitTesting(false))
        .contentShape(shape).accessibilityElement(children: .contain).accessibilityLabel("Automatic analysis")
    }
}
