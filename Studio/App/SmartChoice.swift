import StudioKit
import SwiftUI

struct SmartChoice: View {
    let change: SmartChange
    let keep: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(change.name).fontWeight(.medium)
            Text("Changed here and in Rekordbox. Choose which one to keep.").font(.system(size: 13)).fixedSize(horizontal: false, vertical: true)
            HStack(alignment: .top, spacing: 12) {
                side("NU CRATE", change.mine, true)
                side("Rekordbox", change.theirs, false)
            }.fixedSize(horizontal: false, vertical: true)
        }.padding(.horizontal, 22).padding(.vertical, 9)
    }

    private func side(_ title: String, _ side: SmartSide?, _ mine: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.tertiary)
            if let side {
                Text(side.name).foregroundStyle(Theme.ink)
                Text((side.lines.count > 1 ? side.all ? "All of\n" : "Any of\n" : "") + side.lines.joined(separator: "\n")).foregroundStyle(Theme.secondary)
                Text("\(trackCount(side.tracks)), in \(side.folder)").monospacedDigit().foregroundStyle(Theme.tertiary)
            } else {
                Text("Deleted").foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: 0)
            Button { keep(mine) } label: { Text("Keep this one").outline() }.accessibilityLabel("Keep the version in \(title)")
        }
        .font(.system(size: 13)).padding(14).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(StudioInk.edge))
    }
}
