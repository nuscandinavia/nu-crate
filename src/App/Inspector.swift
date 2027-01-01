import AppKit
import AVFoundation
import ImageIO
import StudioKit
import SwiftUI

struct SidePanel: View {
    let lib: Library
    @AppStorage("studio.match.open") private var matching = true
    @ObservedObject private var lesson = NoteLesson.shared

    var body: some View {
        let taught = lesson.taught
        VStack(spacing: 0) {
            HStack(spacing: 14) {
                tab("Track info", selected: !matching || taught != nil) {
                    Image(systemName: "info.circle").font(Theme.text(14, .medium))
                } action: { choose(false) }
                .anchorPreference(key: NoteSpot.self, value: .bounds) { NoteSpot.Place(tab: lesson.stage == .shown ? $0 : nil) }
                tab("Matching", selected: matching && taught == nil) {
                    MatchMark(active: matching && taught == nil)
                } action: { choose(true) }
            }
            .padding(.horizontal, 14).frame(maxWidth: .infinity, alignment: .leading).frame(height: 54)
            Rule()
            Group { if matching { MatchPanel(lib: lib) } else { TrackInspector(lib: lib) } }
                .opacity(taught == nil ? 1 : 0).allowsHitTesting(taught == nil).accessibilityHidden(taught != nil)
                .overlay { if let taught { TrackInspector(lib: lib, lesson: taught).background(Theme.paper) } }
        }
        .background(Theme.paper).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(13))
    }

    private func choose(_ next: Bool) {
        lesson.end(away: true)
        matching = next
    }
    private func tab<Icon: View>(_ title: String, selected: Bool, @ViewBuilder icon: () -> Icon, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                icon()
                Text(title).font(Theme.brand(14.5)).fixedSize()
            }
            .foregroundStyle(selected ? Theme.ink : Theme.tertiary).frame(height: 54).contentShape(Rectangle())
        }
        .accessibilityLabel(title).accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Edits use the library's Studio journal. `Covers` and `FileTags` follow it into the song file.
struct TrackInspector: View {
    @ObservedObject var lib: Library
    @ObservedObject private var selection: BrowserSelection
    @ObservedObject private var teaching = NoteLesson.shared
    private let lesson: String?

    init(lib: Library, lesson: String? = nil) {
        self.lib = lib
        self.lesson = lesson
        selection = lib.selection
    }

    var body: some View {
        let ids = lesson.map { [$0] } ?? lib.selectedTracks
        if let track = lib.tracks[lesson ?? lib.selected ?? ""], !ids.isEmpty {
            ScrollViewReader { way in
                ScrollView {
                    InspectorBody(lib: lib, track: track, ids: ids, shared: SharedInfo(ids, lib.tracks), lesson: lesson != nil && teaching.stage == .shown)
                        .padding(.horizontal, 14).padding(.vertical, 14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollDisabled(lesson != nil && teaching.stage == .shown)
                .task(id: lesson) {
                    guard lesson != nil else { return }
                    for wait in [0, 40, 120] {
                        try? await Task.sleep(for: .milliseconds(wait))
                        way.scrollTo(NoteLesson.spot, anchor: .center)
                    }
                }
            }
        } else {
            Text("Select a track").foregroundStyle(Theme.tertiary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

struct SharedInfo {
    private(set) var rating: Int?, genre, key, comment, note: String?
    private(set) var colors = Set<Int>()

    @MainActor init(_ ids: [String], _ tracks: TrackTable<Song>) {
        var first = true
        for id in ids {
            guard let song = tracks[id] else { continue }
            let label = CueKernel.camelot(song.key) ?? song.key
            if first {
                first = false
                (rating, genre, key) = (song.rating, song.genre, label)
                (comment, note) = (song.comment ?? "", song.analysisNote ?? "")
            } else {
                if rating != song.rating { rating = nil }
                if genre != song.genre { genre = nil }
                if key != label { key = nil }
                if comment != song.comment ?? "" { comment = nil }
                if note != song.analysisNote ?? "" { note = nil }
            }
            colors.insert(song.color)
        }
    }
}

enum TrackPalette {
    static func setGenre(_ genre: String, on song: inout Song) {
        guard genre != song.genre else { return }
        song.genre = genre
        song.style = nil
    }
    static let plain = ["None","Pink","Red","Orange","Yellow","Green","Aqua","Blue","Purple"]
    nonisolated(unsafe) private(set) static var names = plain
    @MainActor static func name(_ own: [String]) {
        if own.count == 8 { names = ["None"] + zip(own, plain.dropFirst()).map { $0.isEmpty ? $1 : $0 } }
    }
    static let order = [0,2,3,4,5,6,7,8,1]
    static let colors: [Color] = [.clear] + [0xF870F8,0xF80000,0xF8A030,0xF8E330,0x00E000,0x00C0F8,0x0050F8,0x9808F8].map {
        Color(.sRGB, red: Double($0 >> 16) / 255, green: Double($0 >> 8 & 0xFF) / 255, blue: Double($0 & 0xFF) / 255)
    }
}

private struct InspectorBody: View {
    @ObservedObject var lib: Library
    let track: Song
    let ids: [String]
    let shared: SharedInfo
    let lesson: Bool
    @AppStorage("studio.camelot") private var normalize = true

    private var several: Bool { ids.count > 1 }
    private var unsure: Bool { !several && Analyses.shared.keys.unsure(track, in: lib) }
    private var time: String { track.clock }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack(alignment: .center, spacing: 11) {
                CoverButton(lib: lib, song: track, ids: ids) { if several { CoverGrid(songs: ids.prefix(4).compactMap { lib.tracks[$0] }) } else { InspectorCover(track: track) } }
                VStack(alignment: .leading, spacing: 3) {
                    if several {
                        Text("\(ids.count.formatted()) tracks").font(Theme.text(14, .semibold).monospacedDigit())
                        Text("Changes apply to all of them.").foregroundStyle(Theme.secondary)
                    } else {
                        Text(track.title).font(Theme.text(14, .semibold)).lineLimit(2)
                        Text(track.artist).foregroundStyle(Theme.secondary).lineLimit(1)
                        if !track.album.isEmpty {
                            Text(track.album).font(Theme.text(12)).foregroundStyle(Theme.tertiary)
                                .lineLimit(1)
                        }
                    }
                }
                Spacer(minLength: 0)
                Button { lib.editTags(ids) } label: {
                    Image(systemName: "pencil").font(Theme.text(14, .medium)).foregroundStyle(Theme.secondary)
                        .frame(width: 24, height: 24, alignment: .trailing).contentShape(Rectangle())
                }.frame(height: 66, alignment: .top).help("Edit metadata").accessibilityLabel("Edit metadata")
            }
            HStack(spacing: 6) {
                rating
                if shared.rating == nil { Text("Mixed").foregroundStyle(Theme.tertiary) }
                Spacer(minLength: 0)
                if !several {
                    Text(track.tempo > 0 ? track.tempo.formatted(.number.precision(.fractionLength(0...2))) : "–")
                        .monospacedDigit().lineLimit(1).minimumScaleFactor(0.85)
                        .help("BPM · Adjust in the deck grid controls")
                }
                keyMenu
            }
            if !several { SongListsLine(lib: lib, song: track) }
            if !several { MixedWith(lib: lib, song: track) }
            Rule()
            HStack(spacing: 7) {
                genreMenu
            }
            palette
            MyTagsSection(lib: lib, all: lib.mytags, ids: ids)
            InspectorField(label: "Comments", prompt: shared.comment == nil ? "Mixed" : "Add a comment", value: shared.comment ?? "", ids: ids) { ids, text in
                lib.setComments(ids, text)
            }
            AnalysisNotes(lib: lib, ids: ids, mixed: shared.note == nil, messages: shared.note.map(Song.notes) ?? [], lesson: lesson)
            if !several {
                Rule().padding(.top, 3)
                VStack(spacing: 7) {
                    if unsure { detail("Key", "Unsure") }
                    if lib.guessed(track) { detail("BPM", "Unsure") }
                    detail("Release date", String(track.released.prefix(10)))
                    detail("Label", track.label ?? "")
                    detail("Time", time)
                    detail("Cues", "\(track.hot.count) hot  ·  \(track.memory.count) memory" + (track.loopWords.map { "  ·  " + $0 } ?? ""))
                    if track.beyond > 0 { detail("More hot cues", "\(track.beyond) in Rekordbox (I–P)") }
                    HStack(spacing: 6) {
                        detail("File", URL(fileURLWithPath: track.path).lastPathComponent)
                        Button { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: track.path)]) } label: {
                            Image(systemName: "folder").font(Theme.text(13, .medium)).foregroundStyle(Theme.secondary)
                                .frame(width: 24, height: 24, alignment: .trailing).contentShape(Rectangle())
                        }.help("Show in Finder").accessibilityLabel("Show in Finder")
                    }
                }
                .font(Theme.text(12).monospacedDigit())
            }
        }
    }

    private func edit(_ update: (inout Song) -> Void) { lib.patchInfo(ids: ids, update: update) }

    private func detail(_ name: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(name).foregroundStyle(Theme.tertiary)
            Spacer(minLength: 0)
            Text(value.isEmpty ? "–" : value).foregroundStyle(Theme.secondary)
                .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
        }
    }

    private var rating: some View {
        HStack(spacing: 0) {
            ForEach(1...5, id: \.self) { star in
                let selected = shared.rating == star
                let title = selected ? "Clear rating" : "Rate \(star) of 5"
                Button {
                    edit { $0.rating = selected ? 0 : star }
                } label: {
                    Image(systemName: "star.fill")
                        .font(Theme.text(15, .medium))
                        .foregroundStyle(star <= (shared.rating ?? 0) ? Theme.ink : Theme.faint)
                        .frame(width: 22, height: 30).contentShape(Rectangle())
                }
                .accessibilityLabel(title).accessibilityValue(shared.rating.map { "\($0) of 5" } ?? "Mixed")
            }
        }
    }

    private func pill(_ title: String?, _ placeholder: String) -> some View {
        let empty = title?.isEmpty ?? true
        return HStack(spacing: 5) {
            Text(empty ? (title == nil ? "Mixed" : placeholder) : title ?? "").font(Theme.text(13, .medium))
                .foregroundStyle(empty ? Theme.tertiary : Theme.ink)
                .lineLimit(1).minimumScaleFactor(0.8)
            Spacer(minLength: 0)
            Image(systemName: "chevron.down").font(Theme.text(9, .semibold)).foregroundStyle(Theme.secondary)
        }
        .padding(.horizontal, 12).frame(height: 30)
        .overlay(Capsule(style:.circular).strokeBorder(StudioInk.edge)).contentShape([.interaction, .focusEffect], Capsule(style:.circular))
    }

    private var keyMenu: some View {
        Menu {
            Button("Clear key") { edit { $0.key = "" } }
            Divider()
            ForEach(["A","B"], id: \.self) { mode in
                Menu(mode == "A" ? "Minor" : "Major") {
                    ForEach(1...12, id: \.self) { n in
                        let key = "\(n)\(mode)"
                        Button { if unsure, shared.key == key { lib.setKeys([(track.id, track.key, "Key")]) } else { edit { $0.key = key } } } label: {
                            if shared.key == key { Label(CueKernel.label(key, camelot: normalize), systemImage: "checkmark") } else { Text(CueKernel.label(key, camelot: normalize)) }
                        }
                    }
                }
            }
        } label: { pill(shared.key.map { CueKernel.label($0, camelot: normalize) }, "Key") }
        .menuStyle(.button).menuIndicator(.hidden).frame(width: several ? 78 : 67)
        .accessibilityLabel("Musical key").accessibilityValue(shared.key ?? "Mixed")
    }

    private var genreMenu: some View {
        Menu {
            Button("Clear genre") { parent("") }
            Divider()
            ForEach(OwnWords.genres(lib), id: \.self) { genre in
                Button { parent(genre) } label: {
                    if genre == shared.genre { Label(genre, systemImage: "checkmark") } else { Text(genre) }
                }
            }
        } label: { pill(shared.genre, "Genre") }
        .menuStyle(.button).menuIndicator(.hidden)
        .accessibilityLabel("Genre").accessibilityValue(shared.genre ?? "Mixed")
    }

    private var palette: some View {
        HStack(spacing: 0) {
            ForEach(TrackPalette.order, id: \.self) { i in
                let name = TrackPalette.names[i]
                let help = name
                Button { tint(i) } label: {
                    ZStack {
                        if i == 0 {
                            Image(systemName: "nosign").font(Theme.text(14)).foregroundStyle(Theme.secondary)
                        } else {
                            Circle().fill(TrackPalette.colors[i]).frame(width: 15, height: 15)
                        }
                        Circle().strokeBorder(!shared.colors.contains(i) ? .clear : shared.colors.count == 1 ? Theme.ink : Theme.tertiary, lineWidth: 1.3)
                            .frame(width: 22, height: 22)
                    }.frame(maxWidth: .infinity, minHeight: 26).contentShape(Rectangle())
                }
                .help(help)
                .accessibilityLabel(name + " track color")
                .accessibilityAddTraits(shared.colors == [i] ? .isSelected : [])
                .accessibilityValue(shared.colors.count > 1 && shared.colors.contains(i) ? "On some tracks" : "")
            }
        }
    }

    private func parent(_ next: String) {
        edit { song in
            TrackPalette.setGenre(next, on: &song)
        }
    }

    private func tint(_ index: Int) {
        edit { song in
            song.color = index
            song.style = nil
        }
    }
}

struct CoverGrid: View {
    let songs: [Song]
    var side: CGFloat = 32
    var body: some View {
        VStack(spacing: 2) {
            ForEach(0..<2, id: \.self) { row in
                HStack(spacing: 2) {
                    ForEach(0..<2, id: \.self) { column in
                        let n = row * 2 + column
                        if songs.indices.contains(n) { InspectorCover(track: songs[n], side: side) } else { Theme.fill.frame(width: side, height: side) }
                    }
                }
            }
        }.clipShape(RoundedRectangle(cornerRadius: 4)).accessibilityHidden(true)
    }
}

struct InspectorCover: View {
    let track: Song
    var side: CGFloat = 66
    @State private var loaded: (key: [String], image: CGImage?)?
    @State private var turn = 0
    private var key: [String] { [track.path, track.artwork ?? "", track.artOverride ?? ""] }
    private var art: CGImage? {
        if let loaded, loaded.key == key { return loaded.image }
        return [160, 112, 72].lazy.compactMap { TrackArt.cached(track.path, track.artwork, width: $0, override: track.artOverride) }.first
    }

    var body: some View {
        Group {
            if let art { Image(decorative: art, scale: 2).resizable().scaledToFill() }
            else { Image(systemName: "music.note").font(.title2).foregroundStyle(Theme.tertiary) }
        }
        .frame(width: side, height: side).background(Theme.fill)
        .clipShape(RoundedRectangle(cornerRadius: side == 66 ? 4 : 0))
        .overlay(RoundedRectangle(cornerRadius: side == 66 ? 4 : 0).strokeBorder(Theme.hairline))
        .accessibilityLabel("Cover for " + track.title)
        .onReceive(StudioCovers.changed) { if $0.contains(track.path) { turn += 1 } }
        .task(id: key + ["\(turn)"]) {
            let wanted = key, image = await TrackArt.load(track.path, track.artwork, override: track.artOverride)
            if !Task.isCancelled { loaded = (wanted, image) }
        }
    }

}

private struct InspectorField: View {
    let label, prompt, value: String
    let ids: [String]
    let save: ([String], String) -> Void
    @FocusState private var editing: Bool
    @State private var draft: (ids: [String], old: String, text: String)?

    private var typed: String? { draft?.ids == ids ? draft?.text : nil }
    private func finish() {
        guard let done = draft else { return }
        draft = nil
        if done.text != done.old { save(done.ids, done.text) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(label).font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary)
            TextField(label, text: Binding(get: { typed ?? value }, set: { draft = (ids, value, $0) }), prompt: Text(verbatim: ""), axis: .vertical)
                .focused($editing).defaultFocus($editing,false).textFieldStyle(.plain).lineLimit(1...4)
                .studioPrompt(prompt, shown: (typed ?? value).isEmpty && !editing)
                .accessibilityLabel(label)
                .padding(.horizontal, 12).padding(.vertical, 8).frame(minHeight: 34)
                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(editing ? StudioInk.second : StudioInk.edge)
                    .allowsHitTesting(false))
                .contentShape(Rectangle()).onTapGesture { editing = true }
                .onKeyPress(.return, phases: .down) { key in
                    if key.modifiers.contains(.shift) { return .ignored }
                    editing = false
                    return .handled
                }
                .onExitCommand { draft = nil; editing = false }
                .background {
                    if editing {
                        InspectorBoundary { editing = false }
                    }
                }
                .onChange(of: editing) {
                    if !editing { finish() }
                }
                .onChange(of: ids) { finish(); editing = false }
                .onDisappear { finish() }
                .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in finish() }
        }
    }
}
