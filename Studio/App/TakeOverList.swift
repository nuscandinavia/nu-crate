import SwiftUI
import StudioKit

struct TakeOverList: View {
    @ObservedObject var takeOver: TakeOver
    @ObservedObject private var plans = KeyboardPlans.shared
    static let names: CGFloat = 108

    var body: some View {
        if let found = takeOver.found {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(found.lines) { line in
                    row(line.name) { Text(line.text).foregroundStyle(takeOver.taken ? Theme.ink : Theme.secondary).fixedSize(horizontal: false, vertical: true) }
                    Rule()
                }
                row("Shortcuts") {
                    VStack(alignment: .leading, spacing: 7) {
                        StudioSegments(label: "Shortcuts", values: [false, true], value: Binding { takeOver.theirKeys } set: { takeOver.useKeys($0) }, height: 32) { $0 ? "REKORDBOX" : "ZK SPLIT" }.fixedSize()
                        if !takeOver.keysNote.isEmpty { small(takeOver.keysNote) }
                    }
                }
                if !found.lines.isEmpty { foot(found).padding(.top, 14) }
            }.font(Theme.text(14)).buttonStyle(.plain)
        }
    }

    private func row(_ name: String, @ViewBuilder _ value: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 16) {
            Text(name).foregroundStyle(Theme.tertiary).frame(width: Self.names, alignment: .leading)
            value().frame(maxWidth: .infinity, alignment: .leading)
        }.padding(.vertical, 11).accessibilityElement(children: .contain)
    }
    private func small(_ text: String) -> some View {
        Text(text).font(Theme.text(13)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private func foot(_ found: TakeOver.Found) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(found.left, id: \.self, content: small)
            }
            Spacer(minLength: 0)
            Button { takeOver.taken ? takeOver.undo() : takeOver.take() } label: {
                Text(takeOver.taken ? "Undo" : "Use these settings").font(Theme.text(13)).outline()
            }.fixedSize()
        }
    }
}
