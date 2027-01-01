import SwiftUI
import StudioKit

private func short(_ path: String) -> String {
    let home = NSHomeDirectory() + "/"
    return path.hasPrefix(home) ? "~/" + path.dropFirst(home.count) : path
}

private let details: KeyValuePairs = ["color": "color", "comment": "comment", "genre": "genre", "label": "label", "released": "release", "year": "year", "artist": "artist", "album": "album",
                                      "key": "key", "cover": "cover", "remixer": "remixer", "composer": "composer", "original": "original artist", "lyricist": "lyricist",
                                      "track": "track number", "disc": "disc", "subtitle": "mix name", "isrc": "ISRC"]
private let loops = "The other copy has saved loops"

private func named(_ adds: [UpkeepReport.Add]) -> [String] {
    let adds = Set(adds.map(\.name))
    return details.filter { adds.contains($0.key) && !($0.key == "year" && adds.contains("released")) }.map(\.value)
}

private struct UpkeepButton: View {
    let title: String
    var main = false
    let action: () -> Void

    init(_ title: String, main: Bool = false, _ action: @escaping () -> Void) { (self.title, self.main, self.action) = (title, main, action) }

    var body: some View {
        Button(action: action) { Text(title).font(.system(size: 13, weight: .medium)).monospacedDigit().fixedSize().outline(main) }
    }
}

struct UpkeepPage: View {
    let lib: Library
    @ObservedObject var upkeep: Upkeep

    var body: some View {
        Group {
            if let report = upkeep.report { results(report) } else { waiting }
        }
        .onAppear { upkeep.start() }
        .onChange(of: lib.refresh.count) { upkeep.start() }
    }

    @ViewBuilder private var waiting: some View {
        VStack(spacing: 18) {
            switch upkeep.phase {
            case .checking(let stage, let part):
                UpkeepProgress(stage: stage, part: part).frame(width: 280)
                UpkeepButton("Cancel") { upkeep.cancel() }
            case .failed(let why):
                Text(why)
                UpkeepButton("Check again") { upkeep.start() }
            default:
                Text("The library is not checked yet.").foregroundStyle(Theme.secondary)
                UpkeepButton("Check") { upkeep.start() }
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func results(_ report: UpkeepReport) -> some View {
        Group {
            if report.clear && upkeep.left.isEmpty {
                VStack(spacing: 8) {
                    Text("Everything is in place").font(Theme.brand(18))
                    Text("No missing files and no duplicates.").foregroundStyle(Theme.tertiary)
                    if report.apart > 0 { apart(report.apart).padding(.top, 14) }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        away(report)
                        missing(report)
                        duplicates("Duplicates", report.groups.filter { $0.kind == "same" })
                        duplicates("Other masters", report.groups.filter { $0.kind == "master" })
                        leftovers(report)
                    }.padding(.horizontal, 19).padding(.bottom, 26).disabled(upkeep.writing != nil)
                }
            }
        }
    }

    private func heading(_ title: String, _ count: Int) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Text(title).font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
            Text(count.formatted()).font(.system(size: 13).monospacedDigit()).foregroundStyle(Theme.tertiary)
        }
    }

    @ViewBuilder private func away(_ report: UpkeepReport) -> some View {
        if !report.volumes.isEmpty || !report.unreadable.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(report.volumes, id: \.name) { volume in
                    Text("“\(volume.name)” is not connected. \(trackCount(volume.count)) \(volume.count == 1 ? "is" : "are") on it.")
                }
                if !report.unreadable.isEmpty {
                    Text("\(report.unreadable.count == 1 ? "1 file" : "\(report.unreadable.count.formatted()) files") cannot be read.")
                    ForEach(report.unreadable.prefix(50), id: \.self) { id in
                        if let song = lib.tracks[id] { Text(song.title + "  ·  " + short(song.path)).font(.system(size: 12.5)).foregroundStyle(Theme.tertiary) }
                    }
                }
            }.foregroundStyle(Theme.secondary).padding(.vertical, 18).fixedSize(horizontal: false, vertical: true)
            Rule()
        }
    }

    @ViewBuilder private func missing(_ report: UpkeepReport) -> some View {
        if !report.missing.isEmpty {
            HStack {
                heading("Missing files", report.missing.count)
                Spacer()
                let sure = upkeep.sureFiles
                if sure.count > 1 { UpkeepButton("Relink \(sure.count.formatted()) sure", main: true) { upkeep.relink(sure) } }
            }.padding(.top, 20).padding(.bottom, 8)
            ForEach(report.missing) { lost in
                if let song = lib.tracks[lost.id] {
                    MissingRow(upkeep: upkeep, lost: lost, song: song)
                    Rule()
                }
            }
        }
    }

    @ViewBuilder private func duplicates(_ title: String, _ groups: [UpkeepReport.Group]) -> some View {
        if !groups.isEmpty {
            let sure = groups.filter { $0.sure && $0.ready }
            HStack {
                heading(title, groups.count)
                Spacer()
                if sure.count > 1, !upkeep.asking { UpkeepButton("Merge \(sure.count.formatted()) sure…", main: true) { upkeep.open = nil; upkeep.asking = true } }
            }.padding(.top, 24).padding(.bottom, 8)
            if upkeep.asking, title == "Duplicates" { MergeAll(upkeep: upkeep, groups: sure) }
            ForEach(groups) { group in
                DuplicateRow(lib: lib, upkeep: upkeep, group: group)
                Rule()
            }
        }
    }

    @ViewBuilder private func leftovers(_ report: UpkeepReport) -> some View {
        if !upkeep.left.isEmpty || report.apart > 0 {
            VStack(alignment: .leading, spacing: 12) {
                if !upkeep.left.isEmpty {
                    HStack(spacing: 10) {
                        Text(upkeep.left.count == 1 ? "1 merged file is still on disk" : "\(upkeep.left.count.formatted()) merged files are still on disk").foregroundStyle(Theme.secondary)
                        Spacer()
                        UpkeepButton("Forget") { upkeep.forget() }
                        UpkeepButton("Show in Finder") { upkeep.reveal(upkeep.left) }
                    }
                }
                if report.apart > 0 { apart(report.apart) }
            }.monospacedDigit().padding(.top, 24)
        }
    }

    private func apart(_ count: Int) -> some View {
        HStack(spacing: 10) {
            Text(count == 1 ? "1 group is kept as it is" : "\(count.formatted()) groups are kept as they are").monospacedDigit().foregroundStyle(Theme.tertiary)
            UpkeepButton("Show again") { upkeep.bringBack() }
        }
    }
}

struct UpkeepHeading: View {
    @ObservedObject var upkeep: Upkeep

    var body: some View {
        if let report = upkeep.report {
            state(report)
            Spacer(minLength: 12)
            if upkeep.writing == nil {
                if case .checking = upkeep.phase { UpkeepButton("Cancel") { upkeep.cancel() } } else {
                    if upkeep.undoable { UpkeepButton("Undo") { _ = upkeep.undo() } }
                    UpkeepButton("Check again") { upkeep.start() }
                }
            }
        } else { Spacer() }
    }

    @ViewBuilder private func state(_ report: UpkeepReport) -> some View {
        if let writing = upkeep.writing { UpkeepProgress(stage: writing, part: nil).frame(width: 240) } else {
            switch upkeep.phase {
            case .checking(let stage, let part): UpkeepProgress(stage: stage, part: part).frame(width: 240)
            case .failed(let why): Text(why).foregroundStyle(Theme.secondary)
            default: Text(trackCount(report.checked) + " checked").monospacedDigit().foregroundStyle(Theme.tertiary)
            }
        }
    }
}

private struct UpkeepProgress: View {
    let stage: String
    let part: Double?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(stage)
                Spacer()
                if let part { Text(part.formatted(.percent.precision(.fractionLength(0)))).monospacedDigit().foregroundStyle(Theme.tertiary) }
            }.font(.system(size: 13, weight: .medium))
            GeometryReader { area in
                Capsule().fill(StudioInk.rule)
                Capsule().fill(Theme.ink).frame(width: area.size.width * min(1, max(0, part ?? 0)))
            }.frame(height: 2)
        }.accessibilityElement(children: .combine)
    }
}

private struct UpkeepTitle: View {
    let song: Song

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(song.title).font(.system(size: 13.5, weight: .medium)).foregroundStyle(Theme.ink)
            Text(song.artist).font(.system(size: 12.5)).foregroundStyle(Theme.secondary)
        }.fixedSize(horizontal: false, vertical: true)
    }
}

private struct MissingRow: View {
    @ObservedObject var upkeep: Upkeep
    let lost: UpkeepReport.Lost
    let song: Song
    @State private var picked: String?

    private var choice: UpkeepReport.Choice? { lost.options.first { $0.path == picked } ?? lost.options.first }

    var body: some View {
        HStack(alignment: .center, spacing: 18) {
            UpkeepTitle(song: song).frame(maxWidth: 300, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                if let choice {
                    Text(choice.why).foregroundStyle(choice.fits ? Theme.ink : Theme.secondary)
                    Text(short(choice.path)).font(.system(size: 12)).foregroundStyle(Theme.tertiary)
                } else {
                    Text("No file fits").foregroundStyle(Theme.secondary)
                    Text(short(song.path)).font(.system(size: 12)).foregroundStyle(Theme.tertiary)
                }
            }.font(.system(size: 13)).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            if lost.options.count > 1 {
                StudioChoice(label: "File for \(song.title)", values: Array(lost.options.indices), value: Binding(get: { lost.options.firstIndex { $0.path == choice?.path } ?? 0 },
                                                                                                                    set: { picked = lost.options[$0].path })) { "File \($0 + 1) of \(lost.options.count)" }
            }
            UpkeepButton("Choose…") { upkeep.choose(lost) }.accessibilityLabel("Choose a file for \(song.title)")
            if let choice { UpkeepButton("Relink", main: choice.sure && upkeep.sureFiles.count == 1) { upkeep.relink([(lost, choice)]) }.accessibilityLabel("Relink \(song.title)") }
        }.padding(.vertical, 11)
    }
}

private struct MergeAll: View {
    let upkeep: Upkeep
    let groups: [UpkeepReport.Group]

    private var gains: String {
        let names = groups.map { named(upkeep.adds($0)) }, count = Dictionary(names.joined().map { ($0, 1) }, uniquingKeysWith: +)
        let most = details.map(\.value).filter { count[$0] != nil }.sorted { count[$0]! > count[$1]! }.prefix(2)
        return most.isEmpty ? "" : "Missing details such as \(most.formatted(.list(type: .and))) are filled in. "
    }

    var body: some View {
        let gone = groups.reduce(0) { $0 + $1.tracks.count - 1 }
        VStack(alignment: .leading, spacing: 14) {
            Text("\(trackCount(gone)) \(gone == 1 ? "leaves" : "leave") Rekordbox. The best cues, highest rating, oldest date added, playlists, My Tags, plays and history stay on the kept tracks. \(gains)Every audio file stays on disk.")
                .monospacedDigit().foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                UpkeepButton("Merge \(groups.count.formatted())", main: true) { upkeep.merge(groups) }
                UpkeepButton("Cancel") { upkeep.asking = false }
            }
        }.padding(18).frame(maxWidth: .infinity, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(StudioInk.edge)).padding(.bottom, 10)
    }
}

struct DuplicateRow: View {
    let lib: Library
    @ObservedObject var upkeep: Upkeep
    let group: UpkeepReport.Group

    private var open: Bool { upkeep.open == group.id }
    private var song: Song? { lib.tracks[group.keep] }
    private var why: [String] { group.why.filter { $0 != loops || song?.loopWords == nil } }

    var body: some View {
        if let song {
            VStack(alignment: .leading, spacing: 0) {
                Button { upkeep.asking = false; upkeep.open = open ? nil : group.id } label: {
                    HStack(spacing: 18) {
                        UpkeepTitle(song: song).frame(maxWidth: 380, alignment: .leading)
                        Text(why.joined(separator: ". ")).font(.system(size: 13)).foregroundStyle(group.sure ? Theme.tertiary : Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                        Text("\(group.tracks.count) copies").font(.system(size: 13).monospacedDigit()).foregroundStyle(Theme.tertiary).fixedSize()
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.tertiary).frame(width: 14)
                    }.padding(.vertical, 11).contentShape(Rectangle())
                }.accessibilityLabel((["\(song.title), \(group.tracks.count) copies"] + why).joined(separator: ". ")).accessibilityValue(open ? "Open" : "Closed")
                if open { preview.padding(.bottom, 18).padding(.top, 4) }
            }
        }
    }

    private var preview: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 12) { ForEach(group.tracks) { card($0) } }
            Text(group.ready ? outcome : problem).font(.system(size: 13)).monospacedDigit().foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                UpkeepButton("Merge", main: true) { upkeep.merge([group]) }.disabled(!group.ready).opacity(group.ready ? 1 : 0.35)
                UpkeepButton(group.tracks.count == 2 ? "Keep both" : "Keep all") { upkeep.keepApart(group) }
                Spacer()
                UpkeepButton("Show in Finder") { upkeep.reveal(group.tracks.filter(\.here).compactMap { lib.tracks[$0.id]?.path }) }
            }
        }
    }

    private var problem: String {
        guard group.member(group.file)?.here == true else { return "The file of this copy is missing. Use the other file." }
        return group.gap == nil ? "The cues do not fit this file. Take both from the same copy."
            : "The files start \(Int(((group.gap ?? 0) * 1000).rounded())) ms apart, so the cues do not fit. Take both from the same copy."
    }

    private var outcome: String {
        let songs = group.ids.compactMap { lib.original[$0] }, kept = lib.tracks[group.keep]
        let cues = (kept?.hot.count ?? 0) + (kept?.memory.count ?? 0), stars = upkeep.own(group.keep).contains("rating") ? kept?.rating ?? 0 : songs.map(\.rating).max() ?? 0
        let lists = Set(lib.lists.filter { $0.kind != 1 && $0.kind != 4 && !Set($0.ids).isDisjoint(with: group.ids) }.map(\.id)).count
        let plays = group.ids.reduce(0) { $0 + (lib.past.plays($1) ?? 0) }
        let parts = ["\(cues) \(cues == 1 ? "cue" : "cues")", stars > 0 ? "\(stars) \(stars == 1 ? "star" : "stars")" : nil,
                     lists > 0 ? "\(lists) \(lists == 1 ? "playlist" : "playlists")" : nil, plays > 0 ? "\(plays) \(plays == 1 ? "play" : "plays")" : nil].compactMap { $0 }
        return ["One track stays with " + parts.formatted(.list(type: .and)), gains, "Every audio file stays on disk"].compactMap { $0 }.joined(separator: ". ") + "."
    }

    private var gains: String? {
        let adds = upkeep.adds(group), names = named(adds)
        let parts = [names.isEmpty ? nil : "Adds " + names.formatted(.list(type: .and)), adds.contains { $0.name == "added" } ? "Keeps the oldest date added" : nil].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: ". ")
    }

    private func line(_ name: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(name).foregroundStyle(Theme.tertiary).frame(width: 80, alignment: .leading)
            Text(value.isEmpty ? "–" : value).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private func card(_ member: UpkeepReport.Member) -> some View {
        if let song = lib.tracks[member.id] {
            let cues = [song.hot.count > 0 ? "\(song.hot.count) hot" : nil, song.memory.count > 0 ? "\(song.memory.count) memory" : nil, song.loopWords, song.protected ? "protected" : nil].compactMap { $0 }
            VStack(alignment: .leading, spacing: 7) {
                UpkeepTitle(song: song).padding(.bottom, 5)
                line("Cues", cues.joined(separator: ", "))
                line("Rating", String(repeating: "★", count: song.rating))
                line("Playlists", upkeep.lists[song.id].map { "\($0)" } ?? "")
                line("My Tag", lib.tagText(song.id) ?? "")
                line("Play count", lib.past.plays(song.id).map { "\($0)" } ?? "")
                line("Release date", song.released)
                line("File", member.here ? member.facts?.text ?? "" : "Missing")
                line("Location", short(song.path))
                HStack(spacing: 8) {
                    pick("Keep cues", group.keep == member.id, song) { upkeep.pick(group, keep: member.id) }
                    pick("Keep file", group.file == member.id, song) { upkeep.pick(group, file: member.id) }.disabled(!member.here)
                }.padding(.top, 7)
            }.font(.system(size: 12.5)).monospacedDigit().padding(16).frame(maxWidth: .infinity, alignment: .topLeading)
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(StudioInk.edge))
        }
    }

    private func pick(_ title: String, _ on: Bool, _ song: Song, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if on { Image(systemName: "checkmark").font(.system(size: 11, weight: .semibold)) }
                Text(title)
            }.font(.system(size: 12.5, weight: .medium)).fixedSize().outline(lit: on)
        }.accessibilityAddTraits(on ? .isSelected : []).accessibilityLabel("\(title) of \(song.title)")
    }
}
