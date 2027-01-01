import SwiftUI
import StudioKit

struct CodexOffer: View {
    static let name = "Assisted Analysis", words = "Codex receives measurements and notes · no audio"
    var waiting = 0
    @ObservedObject var pass = SecondPass.shared
    @AppStorage(CodexLink.key) private var on = false
    @AppStorage(SecondPass.paid) private var paid = false

    var body: some View {
        CodexSection(status: status, live: on && usable, working: false, levels: pass.state != .missing, usage: pass.state == .ready && !pass.costs, waiting: waiting, usable: usable, turn: pass.turn) { control }
            .task { await pass.look() }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in Task { await pass.look(after: 5) } }
    }

    private var usable: Bool { !pass.signing && (pass.state == .key || pass.state == .ready) && (paid || pass.state == .ready && !pass.costs) }
    private var status: String? {
        if pass.state == .missing { return "Codex not installed" }
        guard on else { return nil }
        if pass.signing { return "Continue in browser" }
        return switch pass.state {
        case .signedOut: "Signed out"
        case .old: "Codex outdated"
        case .other: "Account not supported"
        case .key: "API key"
        case .ready: CodexMeter.shared.plan?.name
        default: nil
        }
    }

    @ViewBuilder private var control: some View {
        if pass.state == .missing { link("Get Codex", CodexLink.site) } else if on {
            if pass.signing { Button { pass.cancel() } label: { Text("Cancel").outline() }.accessibilityLabel("Cancel sign-in") } else {
                switch pass.state {
                case .signedOut: Button { pass.sign() } label: { Text("Sign in").fontWeight(.medium).outline() }.accessibilityLabel("Sign in to Codex")
                case .old: link("Update Codex", CodexLink.site)
                case .key, .ready:
                    if (pass.state == .key || pass.costs) && !paid { Button { paid = true; pass.allow() } label: { Text("Allow").fontWeight(.medium).outline() }.accessibilityLabel("Allow paid Codex use") }
                    else if pass.state == .ready { link("Usage", SecondPass.usage) }
                default: EmptyView()
                }
            }
        }
    }

    private func link(_ title: String, _ url: URL) -> some View {
        Button { NSWorkspace.shared.open(url) } label: { Text(title).outline() }
    }
}

struct NotesWaiting: View {
    var usable = true
    @ObservedObject var reviews = EditReviews.shared
    @ObservedObject var queue = ReviewQueue.shared

    var body: some View {
        if let open = reviews.question {
            HStack(spacing: 10) {
                Text(open.text).font(Theme.text(13)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 4)
                Button { reviews.decide(true) } label: { Text(open.send).fontWeight(.medium).outline(true) }.fixedSize().disabled(!usable)
                Button { reviews.decide(false) } label: { Text(open.keep).outline() }.fixedSize()
            }.frame(minHeight: 38).accessibilityElement(children: .contain).accessibilityLabel("Notes waiting for review")
        }
    }
}
