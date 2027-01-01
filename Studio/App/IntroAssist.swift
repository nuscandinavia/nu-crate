import SwiftUI
import StudioKit

struct IntroAssist: Equatable {
    enum State: String { case ready, missing, signedOut = "signedout", signing, old, other, key, credits }
    var on = false, paid = false, state = State.ready
    var json: [String: Any] { ["on": on, "state": state.rawValue] }

    var switches: Bool { state != .missing }
    var step: (title: String, label: String)? {
        switch state {
        case .missing: ("Get Codex", "Get Codex")
        case .signedOut where on || !switches: ("Sign in", "Sign in to Codex")
        case .signing: ("Cancel", "Cancel sign-in")
        case .old where on: ("Update Codex", "Update Codex")
        case .key where on && !paid, .credits where on && !paid: ("Allow", "Allow paid Codex use")
        default: nil
        }
    }
}

@MainActor enum IntroCodex {
    private static var pass: SecondPass { .shared }
    static var now: IntroAssist {
        let state: IntroAssist.State = switch pass.state {
        case .missing: .missing
        case .signedOut: .signedOut
        case .old: .old
        case .other: .other
        case .key: .key
        default: pass.costs ? .credits : .ready
        }
        return IntroAssist(on: pass.on, paid: pass.allowed, state: pass.signing ? .signing : state)
    }
    static func look(after pause: TimeInterval = 60) async { await pass.look(after: pause) }
    static func turn(_ on: Bool) { pass.turn(on) }
    static func act(_ state: IntroAssist.State) {
        switch state {
        case .missing, .old: NSWorkspace.shared.open(CodexLink.site)
        case .signedOut: pass.sign()
        case .signing: pass.cancel()
        case .key, .credits: pass.allow()
        default: break
        }
    }
}

struct IntroAssistRow: View {
    @ObservedObject var story: IntroStory
    let k: Double
    @FocusState private var reached: Bool

    var body: some View {
        let assist = story.facts.assist
        HStack(spacing: 12 * k) {
            if assist.switches {
                IntroPair(name: CodexOffer.name, names: ["On", "Off"], second: !assist.on, k: k) { story.assist(!$0) }.focused($reached)
            }
            if let step = assist.step {
                Button(step.title) { story.actions.codex(assist.state) }.buttonStyle(IntroPill(k: k)).focused($reached).accessibilityLabel(step.label)
            }
            if story.look.next > 0 { Button("Continue") { story.next() }.buttonStyle(IntroPill(strong: true, k: k)) }
        }.fixedSize().modifier(IntroShown(value: story.look.assist)).onHover { story.hold($0, for: \.assist) }
            .onChange(of: reached) { story.hold($1, for: \.assist) }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in Task { await story.actions.look() } }
    }
}
