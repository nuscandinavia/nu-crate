import SwiftUI
import StudioKit

struct RemovePanel: View {
    @ObservedObject var lib: Library
    @State var disk = false
    @State private var plan: RemovalPlan?
    @State private var failed = false
    private let ids = RemovalDraft.ids

    private var name: String? {
        guard ids.count == 1, let song = lib.tracks[ids[0]] else { return nil }
        return [song.artist, song.title].filter { !$0.isEmpty }.joined(separator: " – ")
    }

    static func lines(_ plan: RemovalPlan) -> [String] {
        func files(_ n: Int) -> String { n == 1 ? "1 file" : "\(n.formatted()) files" }
        let folders = plan.folders == 0 ? "." : ", and \(plan.folders == 1 ? "1 folder" : "\(plan.folders.formatted()) folders") with only a cover left."
        var lines = [plan.files == 0 ? "No file can go to the Trash." : "\(files(plan.files)) \(plan.files == 1 ? "goes" : "go") to the Trash" + folders]
        func stays(_ n: Int, _ one: String, _ many: String) { if n > 0 { lines.append("\(files(n)) \(n == 1 ? one : many)") } }
        stays(plan.stays.shared, "stays. Another track uses it.", "stay. Other tracks use them.")
        stays(plan.stays.locked, "stays. It is locked.", "stay. They are locked.")
        stays(plan.stays.volume, "stays. Its disk has no Trash.", "stay. Their disk has no Trash.")
        stays(plan.stays.missing, "is already missing.", "are already missing.")
        return lines
    }

    private var details: [String] {
        guard disk else { return [] }
        return failed ? ["The files could not be checked."] : plan.map(Self.lines) ?? ["Checking the files"]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(ids.count == 1 ? "Remove this track from the collection?" : "Remove \(trackCount(ids.count)) from the collection?")
                .font(Theme.brand(20)).monospacedDigit().accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 4) {
                if let name { Text(name).foregroundStyle(Theme.ink) }
                Text("Rekordbox follows with the next Publish.").foregroundStyle(Theme.secondary)
            }.padding(.top, 12)
            Button { disk.toggle() } label: {
                HStack(spacing: 10) {
                    Image(systemName: disk ? "checkmark.square.fill" : "square").font(.system(size: 16)).foregroundStyle(disk ? Theme.ink : Theme.secondary).frame(width: 18)
                    Text("Also delete from disk").fontWeight(.medium)
                }.frame(height: 34).contentShape(Rectangle())
            }
            .keyboardShortcut(.space, modifiers: [])
            .accessibilityLabel("Also delete from disk").accessibilityValue(disk ? "On" : "Off").accessibilityAddTraits(.isToggle)
            .padding(.top, 14)
            VStack(alignment: .leading, spacing: 4) {
                ForEach(details, id: \.self) { Text($0).foregroundStyle(Theme.secondary) }
            }.monospacedDigit().padding(.leading, 28).frame(minHeight: 17, alignment: .top)
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                Button { lib.panel = nil } label: { Text("Cancel").outline() }.keyboardShortcut(.cancelAction)
                Button(action: remove) { Text("Remove").fontWeight(.medium).outline(ready) }.keyboardShortcut(.defaultAction).disabled(!ready)
            }.padding(.top, 20)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(25).frame(width: 450, alignment: .leading)
        .task {
            plan = await lib.weighRemoval(ids)
            failed = plan == nil
        }
    }

    private var ready: Bool { !disk || plan != nil }

    private func remove() {
        guard lib.panel == .remove else { return }
        lib.panel = nil
        lib.removeSongs(ids, disk: disk ? plan : nil)
    }
}
