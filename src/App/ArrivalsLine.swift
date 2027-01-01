import SwiftUI
import StudioKit

struct ArrivalTrouble: Identifiable, Equatable {
    enum Act: Equatable { case show, hide, again, swap, fetch, allow }
    let id, title: String
    var note = ""
    let line: String
    var act: Act?, label = ""
    var keys = [UInt64]()
    var urgent = true

    static func sort(_ state: ArrivalState, _ held: (String) -> Song? = { _ in nil }) -> [ArrivalTrouble] {
        var out = [ArrivalTrouble]()
        if state.blocked { out.append(.init(id: "blocked", title: "Automatic import is paused", line: state.note == "newer" ? "A newer version saved the import list. Update NU CRATE." : "The import list cannot be opened. Restore a backup under Settings › Library › Files and backups.")) }
        if let hold = state.hold, hold.count == 2 {
            out.append(.init(id: "hold", title: "Waiting for the music folder", line: hold[0] == "away" ? "Connect the drive “\(hold[1])”." : "The folder cannot be opened."))
        }
        for name in state.away { out.append(.init(id: "away " + name, title: "“\(name)” is not here", line: "New tracks will be added when the folder is available.", urgent: false)) }
        for path in state.shut {
            out.append(.init(id: "shut " + path, title: "“\((path as NSString).lastPathComponent)” is locked", line: "Let NU CRATE open this folder.", act: .allow, label: "Open Settings"))
        }
        if !state.cloud.isEmpty {
            out.append(.init(id: "cloud", title: songs(state.cloud.count) + (state.cloud.count == 1 ? " is" : " are") + " still in iCloud", line: "Added when downloaded.", act: .fetch, label: "Download"))
        }
        for row in state.low {
            let like = row.low < 17_100 ? "128" : "160"
            out.append(.init(id: "low \(row.key)", title: row.title.isEmpty ? row.name : row.title, note: row.artist, line: [1, 4].contains(row.kind) ? "Says \(row.kbps) kbps, sounds like \(like)" : "Says \(form(row.kind)), sounds like \(like) kbps", act: .show, label: "Show in Finder", keys: [row.key]))
        }
        var groups = [String: Int]()
        for row in state.waiting {
            let own = row.twin.flatMap { held($0.id) }, named = !row.title.isEmpty && !row.pack, title = own?.title ?? (named ? row.title : row.name), id = "\(row.key)"
            func one(_ line: String, _ act: Act, _ label: String, _ urgent: Bool = true) -> ArrivalTrouble {
                .init(id: id, title: title, note: own?.artist ?? (named ? row.artist : ""), line: line, act: act, label: label, keys: [row.key], urgent: urgent)
            }
            if row.why == "double" {
                guard let twin = row.twin, twin.better else {
                    out.append(one("Already in your library", .again, "Add anyway", false))
                    continue
                }
                let old = (twin.was as NSString).pathExtension.uppercased(), new = form(row.kind) + ([1, 4].contains(row.kind) ? " \(row.kbps)" : "")
                out.append(one(twin.gone ? "The file in your library is missing" : new.hasPrefix(old) && ![1, 4].contains(row.kind) ? "Better file than yours" : "\(new), yours is \(old)", .swap, "Use this file"))
                continue
            }
            if let (line, act, label) = stuck[row.why] {
                out.append(one(line, act, label))
                continue
            }
            let key = row.group + "/" + row.why, line = left[row.why] ?? "Left out"
            if !row.group.isEmpty, let at = groups[key] { out[at].keys.append(row.key) } else {
                if !row.group.isEmpty { groups[key] = out.count }
                out.append(row.group.isEmpty ? one(line, .again, "Add anyway", false) : .init(id: id, title: (row.group as NSString).deletingPathExtension, line: line, act: .again, label: "Add anyway", keys: [row.key], urgent: false))
            }
        }
        for at in groups.values where out[at].keys.count > 1 {
            let one = out[at]
            out[at] = .init(id: one.id, title: one.title, line: "\(one.keys.count.formatted()) files. \(one.line)", act: one.act, label: "Add all", keys: one.keys, urgent: false)
        }
        return out.filter(\.urgent) + out.filter { !$0.urgent }
    }
    static func songs(_ n: Int) -> String { n == 1 ? "1 track" : "\(n.formatted()) tracks" }
    private static func form(_ kind: Int) -> String { [1: "MP3", 4: "AAC", 5: "FLAC", 11: "WAV", 12: "AIFF"][kind] ?? "" }
    private static let left = ["memo": "Voice memo", "samples": "Samples", "stems": "Stems of one track", "short": "Shorter than a track", "long": "Longer than 25 minutes", "podcast": "Podcast", "speech": "Speech", "silent": "Silent"]
    private static let stuck: [String: (String, Act, String)] = [
        "unreadable": ("The file is damaged", .show, "Show in Finder"), "broken": ("The zip file is damaged. Download it again.", .show, "Show in Finder"),
        "locked": ("The zip file has a password", .show, "Show in Finder"), "large": ("The zip file is too large", .show, "Show in Finder"),
        "full": ("Waiting for space on the disk", .again, "Try again"), "disk": ("Could not be saved", .again, "Try again"),
        "denied": ("This folder is read-only", .show, "Show in Finder"), "taken": ("The music folder has a file with this name", .show, "Show in Finder"),
        "turn": ("Could not be converted", .again, "Try again"), "refused": ("Could not be added", .again, "Try again")
    ]
}

struct ArrivalsStatus: View {
    @ObservedObject var model: Arrivals
    @State private var scans = AnalysisState.now

    init(_ model: Arrivals? = nil) { self.model = model ?? .shared }

    var body: some View {
        if Arrivals.shown, model.ready {
            let urgent = model.troubles.count(where: \.urgent), fresh = model.state.fresh.count, busy = model.state.busy
            HStack(spacing: 12) {
                if model.adding, !scans.running {
                    HStack(spacing: 9) {
                        AnalysisRing(value: Double(busy.done) / Double(max(1, busy.total)))
                        Text("\(min(busy.done + 1, busy.total).formatted()) of \(busy.total.formatted())").monospacedDigit().foregroundStyle(Theme.tertiary)
                    }
                    .font(.system(size: 13)).fixedSize().padding(.horizontal, 12).frame(height: 32)
                    .overlay(Capsule(style: .circular).strokeBorder(Color(white: 0.26)).allowsHitTesting(false))
                    .accessibilityElement(children: .ignore).accessibilityLabel("Adding new music").accessibilityValue("\(busy.done) of \(busy.total)")
                } else if fresh > 0 {
                    Button { model.seen() } label: { Text("\(fresh.formatted()) new \(fresh == 1 ? "track" : "tracks")").monospacedDigit().fixedSize().outline() }
                }
                if urgent > 0 || model.listing {
                    Button { model.listing.toggle() } label: {
                        Label("\(urgent.formatted())", systemImage: "tray.and.arrow.down").monospacedDigit().fixedSize().outline()
                    }
                    .accessibilityLabel("New music").accessibilityValue("\(urgent) waiting")
                    .popover(isPresented: $model.listing, arrowEdge: .bottom) { ArrivalsList(model: model).preferredColorScheme(.dark) }
                }
            }.followsAnalysis($scans)
        }
    }
}

struct ArrivalsList: View {
    @ObservedObject var model: Arrivals
    static let width: CGFloat = 520, most: CGFloat = 7.5

    var body: some View {
        let all = model.troubles
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("New music").font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
                Spacer()
                if all.contains(where: { !$0.keys.isEmpty }) { QuietButton("Clear") { model.act(.hide, all.flatMap(\.keys)) } }
            }.padding(.leading, 22).padding(.trailing, 12).frame(height: 54)
            Rule()
            if all.isEmpty {
                Text("Nothing is waiting.").foregroundStyle(Theme.tertiary).padding(22)
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) { ForEach(all) { ArrivalLineRow(model: model, trouble: $0) } }.padding(.vertical, 6)
                }.scrollBounceBehavior(.basedOnSize).frame(height: min(CGFloat(all.count), Self.most) * ArrivalLineRow.height + 12)
            }
        }
        .font(Theme.text(13.5)).foregroundStyle(Theme.ink).buttonStyle(.plain).frame(width: Self.width).background(Color.black)
    }
}

private struct ArrivalLineRow: View {
    static let height: CGFloat = 58
    let model: Arrivals
    let trouble: ArrivalTrouble

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 3) {
                Text("\(Text(trouble.title).fontWeight(.medium))   \(Text(trouble.note).foregroundStyle(Theme.tertiary))").lineLimit(1).truncationMode(.middle)
                Text(trouble.line).font(Theme.text(13)).foregroundStyle(Theme.secondary).monospacedDigit().lineLimit(1)
            }.frame(maxWidth: .infinity, alignment: .leading).accessibilityElement(children: .combine)
            if let act = trouble.act {
                Button { model.act(act, trouble.keys) } label: { Text(trouble.label).fixedSize().outline() }.accessibilityLabel("\(trouble.label), \(trouble.title)")
            }
            if !trouble.keys.isEmpty {
                Button { model.act(.hide, trouble.keys) } label: {
                    Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.secondary).frame(width: 30, height: 34).contentShape(Rectangle())
                }.accessibilityLabel("Dismiss \(trouble.title)")
            }
        }.padding(.leading, 22).padding(.trailing, 12).frame(height: Self.height)
    }
}
