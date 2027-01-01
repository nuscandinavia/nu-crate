import StudioKit
import SwiftUI

struct SettingsAbout: View {
    let height: CGFloat
    @ObservedObject var updates = Updates.shared

    var body: some View {
        let offer: CGFloat = updates.now.offer != nil && !updates.playing ? 76 : 0, free = height - (updates.now.on ? 356 + offer : 210), small = free < 250
        VStack(alignment: .leading, spacing: 0) {
            AboutSign(version: updates.app.version, build: updates.app.build, small: small).frame(height: max(free, 178))
            if updates.now.on { AboutRow(title: "Updates") { SettingsUpdates(updates: updates) } }
            AboutRow(title: "Licenses") { SettingsLicenses() }
        }.onDisappear { updates.rest() }
    }
}

struct SettingsUpdates: View, SettingsPane {
    @ObservedObject var updates: Updates
    var open: (URL) -> Void = { url in
        if !CommandLine.arguments.contains("--preview") { NSWorkspace.shared.open(url) }
    }
    @AppStorage(Updates.key) private var on = true

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            note(line).monospacedDigit()
            Spacer(minLength: 0)
            Button { updates.check() } label: { Text("Check now").outline() }
                .disabled(updates.checking || updates.playing).opacity(updates.checking || updates.playing ? 0.5 : 1)
                .accessibilityLabel("Check for updates now")
        }
        if let offer = updates.now.offer, !updates.playing { news(offer).padding(.top, 6) }
        VStack(alignment: .leading, spacing: 4) {
            check("Update checks", $on)
            note("GitHub · once a day at most · no library data sent")
        }.padding(.top, 6)
    }

    private var line: String {
        if updates.playing { return "Unavailable during playback" }
        if updates.checking { return "Checking…" }
        switch updates.said {
        case .offline: return "No internet connection"
        case .failed: return "GitHub check failed"
        case .broken: return "Release data unreadable"
        case .nothing: return "No release on GitHub"
        default: break
        }
        guard let seen = updates.now.seen else { return "Not checked yet" }
        let when = SettingsBackup.when(Date(timeIntervalSince1970: seen))
        return (updates.now.kind == .current ? "Up to date · " : "") + "Checked \(when)"
    }

    @ViewBuilder private func news(_ offer: Updates.Offer) -> some View {
        let name = offer.version + (offer.rebuilt ? " (\(Region.spaced(String(offer.build))))" : "")
        let size = Region.spaced(String(max(1, (offer.size + 500_000) / 1_000_000)))
        VStack(alignment: .leading, spacing: 4) {
            switch updates.now.kind {
            case .needs:
                row("\(name) requires macOS \(offer.minimum) or later", spoken: true) {}
            case .skipped:
                row("\(name) skipped", spoken: true) {
                    Button { updates.skip(false) } label: { Text("Undo").outline() }.accessibilityLabel("Undo skipping \(name)")
                }
            default:
                row("\(name) available", spoken: true) {
                    Button { updates.skip(true) } label: { Text("Skip").outline() }
                    Button { if let url = URL(string: offer.page) { open(url) } } label: { Text("Open release page").fontWeight(.medium).outline() }
                }.fontWeight(.medium)
                note("Release notes and download on GitHub · \(size) MB")
            }
        }.monospacedDigit()
    }
}

struct UpdateMark: View {
    @ObservedObject var updates = Updates.shared
    @AppStorage(Updates.key) private var on = true
    let selected: Bool

    var body: some View {
        if on, !updates.playing, updates.now.kind == .offer {
            Circle().fill(selected ? Color.black : Theme.ink).frame(width: 6, height: 6).accessibilityLabel("Update available")
        }
    }
}
