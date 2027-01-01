import SwiftUI
import StudioKit

@_silgen_name("nu_history_change")
private func historyChange(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct SetTape: Decodable, Identifiable, Equatable {
    struct Part: Decodable, Equatable {
        let path: String
        let seconds: Double
        let here: Bool
    }
    let id: String
    let at: Int?
    let seconds: Double
    let parts: [Part]
    let starts: [Double?]

    var here: Bool { parts.allSatisfy(\.here) }
    var name: String { ((parts.first?.path ?? "") as NSString).lastPathComponent }
    var reel: TapeReel { TapeReel(id: id, files: parts.map { URL(fileURLWithPath: $0.path) }, lengths: parts.map(\.seconds)) }
    func playing(at time: Double) -> Int? {
        starts.indices.filter { starts[$0].map { $0 <= time + 0.05 } ?? false }.max { starts[$0]! < starts[$1]! }
    }
}

extension PlayHistory {
    nonisolated static let recordings = "recordings.json", sent = "history-sent.json"

    @discardableResult func change(_ file: String, _ edit: [String: Any]) -> String {
        guard let lib, lib.saves, let input = try? JSONSerialization.data(withJSONObject: edit.merging(["file": lib.data.appendingPathComponent(file).path]) { $1 }),
              let answer = input.withUnsafeBytes({ bytes in kernelAnswer { historyChange(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return "failed" }
        return String(decoding: answer, as: UTF8.self)
    }

    private func record(_ edit: [String: Any]) -> Bool {
        let said = change(Self.recordings, ["recording": edit])
        refresh()
        guard said != "done" else { return true }
        lib?.message = ["sound": "This file cannot be read as music.", "other": "This is another recording. Its length does not fit."][said] ?? "The recording could not be saved here."
        return false
    }

    func keep(_ result: RecordingResult, _ began: Date) {
        _ = record(["keep": ["parts": result.parts, "at": began.timeIntervalSince1970, "seconds": result.seconds, "songs": (result.songs ?? []).map { [$0.id, $0.at] as [Any] }]])
    }

    func renamed(_ from: String, _ to: String) {
        change(Self.recordings, ["recording": ["rename": ["from": from, "to": to]]])
        refresh()
    }

    func deleted(_ path: String, _ files: [(from: URL, to: URL)]) {
        if tape.reel?.files.contains(where: { $0.path == path }) == true { tape.close() }
        _ = record(["drop": ["path": path]])
        remember { past in
            guard files.allSatisfy({ (try? FileManager.default.moveItem(at: $0.to, to: $0.from)) != nil }) else {
                past.lib?.message = "The recording is no longer in the Trash."
                return true
            }
            return past.record(["drop": ["path": path, "back": true]])
        }
        lib?.hint("Recording moved to the Trash. ⌘Z brings it back.")
    }

    func add(_ path: String, to set: PlayedSet) {
        guard let lib else { return }
        _ = record(["add": ["path": path, "set": set.id, "tracks": set.tracks, "catalog": lib.data.appendingPathComponent("catalog.json").path]])
    }

    func find(_ tape: SetTape, at path: String) { _ = record(["find": ["id": tape.id, "path": path]]) }

    func remove(_ tape: SetTape) {
        if self.tape.reel?.id == tape.id { self.tape.close() }
        guard record(["remove": ["id": tape.id]]) else { return }
        remember { $0.record(["back": ["id": tape.id]]) }
        lib?.hint("Removed here. The file stays on disk.")
    }

    func ask(_ words: String, _ start: URL, _ done: (String) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio]
        panel.message = words
        if FileManager.default.fileExists(atPath: start.path) { panel.directoryURL = start }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        done(url.path)
    }

    func jump(_ place: Int) {
        guard let lib, let set = set(lib.folder) else { return }
        let all = set.tapes.filter { $0.here && $0.starts.indices.contains(place) && $0.starts[place] != nil }
        guard let one = all.first(where: { $0.id == tape.reel?.id }) ?? all.first, let at = one.starts[place] else { return }
        tape.seek(one.reel, at)
    }
}

struct SetTapes: View {
    let lib: Library
    let set: PlayedSet
    @ObservedObject var player: TapePlayer

    var body: some View {
        VStack(spacing: 0) {
            ForEach(set.tapes) { tape in
                Group {
                    if tape.here { TapeStrip(lib: lib, set: set, tape: tape, player: player) } else { LostTape(lib: lib, tape: tape) }
                }.padding(.leading, 9).padding(.trailing, tape.here ? 9 : 18).frame(height: 54).contentShape(Rectangle())
                    .contextMenu { TapeActions(lib: lib, set: set, tape: tape) }
                Rule()
            }
        }
    }
}

struct TapeActions: View {
    let lib: Library
    let set: PlayedSet
    let tape: SetTape

    var body: some View {
        Button("Copy recording tracklist") { lib.copyTracklist(set, recording: tape) }
            .disabled(!tape.starts.contains { $0 != nil })
        if tape.here { Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting(tape.reel.files) } }
        else { Button("Locate…") { LostTape.find(tape, lib) } }
        Button("Remove") { lib.past.remove(tape) }
    }
}

private struct LostTape: View {
    let lib: Library
    let tape: SetTape

    static func find(_ tape: SetTape, _ lib: Library) {
        let old = URL(fileURLWithPath: tape.parts.first { !$0.here }?.path ?? tape.name)
        lib.past.ask("Choose “\(old.lastPathComponent)”.", old.deletingLastPathComponent()) { lib.past.find(tape, at: $0) }
    }

    var body: some View {
        HStack(spacing: 10) {
            Text("Recording not found").font(.system(size: 13, weight: .medium)).foregroundStyle(Theme.ink).fixedSize()
            Text(tape.name).font(.system(size: 13)).foregroundStyle(Theme.tertiary).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 8)
            Button { Self.find(tape, lib) } label: { Text("Locate…").fixedSize().outline() }
            Button { lib.past.remove(tape) } label: { Text("Remove").fixedSize().outline() }
        }.font(.system(size: 13, weight: .medium)).padding(.leading, 9)
    }
}

private struct TapeStrip: View {
    let lib: Library
    let set: PlayedSet
    let tape: SetTape
    @ObservedObject var player: TapePlayer
    @State private var drag: Double?

    private var mine: Bool { player.reel?.id == tape.id }
    private var playing: Bool { mine && player.playing }
    private var time: Double { drag ?? (mine ? player.position : 0) }
    private var song: Song? { mine || drag != nil ? tape.playing(at: time).flatMap { lib.tracks[set.tracks[$0]] } : nil }
    private var label: String {
        if let song { return [song.artist, song.title].filter { !$0.isEmpty }.joined(separator: " – ") }
        return tape.at.map { "Recorded " + set.clock($0) } ?? tape.name
    }

    var body: some View {
        HStack(spacing: 12) {
            Button { player.toggle(tape.reel) } label: {
                Image(systemName: playing ? "pause.fill" : "play.fill").font(.system(size: 13)).foregroundStyle(playing ? .black : Theme.ink).frame(width: 34, height: 34)
                    .background(Circle().fill(playing ? Theme.ink : .clear)).overlay(Circle().strokeBorder(playing ? .clear : StudioInk.edge)).contentShape(Circle())
            }.accessibilityLabel(playing ? "Pause recording" : "Play recording")
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 12) {
                    Text(label).foregroundStyle(song == nil ? Theme.tertiary : Theme.secondary).lineLimit(1)
                    Spacer(minLength: 8)
                    Text("\(Recorder.stamp(Int(time)))  /  \(Recorder.stamp(Int(tape.seconds)))").monospacedDigit().foregroundStyle(Theme.tertiary).fixedSize()
                }.font(.system(size: 12.5))
                TapeLine(seconds: tape.seconds, starts: tape.starts.compactMap { $0 }, time: time, lit: mine || drag != nil) { drag = $0 } done: {
                    drag = nil
                    player.seek(tape.reel, $0)
                }
            }
            Menu { TapeActions(lib: lib, set: set, tape: tape) } label: {
                Image(systemName: "ellipsis").font(.system(size: 15, weight: .medium)).foregroundStyle(Theme.tertiary).frame(width: 34, height: 34).contentShape(Rectangle())
            }.menuStyle(.button).menuIndicator(.hidden).fixedSize().help("Recording actions").accessibilityLabel("Actions for the recording")
        }
    }
}

private struct TapeLine: View {
    let seconds: Double
    let starts: [Double]
    let time: Double
    let lit: Bool
    let move: (Double) -> Void
    let done: (Double) -> Void

    var body: some View {
        GeometryReader { area in
            let wide = area.size.width, middle = area.size.height / 2
            let x = { (time: Double) -> CGFloat in wide * min(1, max(0, time / max(1, seconds))) }
            let at = { (x: CGFloat) -> Double in seconds * min(1, max(0, x / max(1, wide))) }
            Canvas { context, size in
                let line = { (from: CGFloat, to: CGFloat, tall: CGFloat) in Path(roundedRect: CGRect(x: from, y: middle - tall / 2, width: to - from, height: tall), cornerRadius: tall / 2) }
                context.fill(line(0, size.width, 3), with: .color(Color(white: 0.22)))
                for start in starts where start > 0.5 {
                    context.fill(Path(CGRect(x: x(start).rounded() - 0.5, y: middle - 5, width: 1, height: 10)), with: .color(Color(white: 0.45)))
                }
                guard lit else { return }
                context.fill(line(0, max(3, x(time)), 3), with: .color(Theme.ink))
                context.fill(Path(ellipseIn: CGRect(x: min(max(0, x(time) - 5), size.width - 10), y: middle - 5, width: 10, height: 10)), with: .color(Theme.ink))
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { move(at($0.location.x)) }.onEnded { done(at($0.location.x)) })
        }.frame(height: 16)
            .accessibilityElement().accessibilityLabel("Recording position").accessibilityValue(Recorder.stamp(Int(time)) + " of " + Recorder.stamp(Int(seconds)))
            .accessibilityAdjustableAction { done(min(seconds, max(0, time + ($0 == .increment ? 30 : -30)))) }
    }
}
