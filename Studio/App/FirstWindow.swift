import AppKit
import SwiftUI
import StudioKit

@MainActor final class FirstNews: ObservableObject {
    enum Phase: Equatable { case idle, reading, ready, failed(String) }
    static let shared = FirstNews()
    @Published private(set) var phase = Phase.idle
    @Published private(set) var songs = [0, 0]
    @Published private(set) var home = RekordboxHome.now
    func tell(_ next: Phase) {
        let place = RekordboxHome.now
        if home != place { home = place }
        if phase != next { phase = next; songs = [0, 0] }
    }
    func look() {
        RekordboxHome.look()
        tell(phase)
    }
    func count(_ now: Int, _ all: Int) { if phase == .reading { songs = [now, all] } }
    var progress: (done: Int, of: Int)? { phase == .reading && songs[1] > 0 ? (songs[0], songs[1]) : nil }
}

struct LibraryTrouble: Error { let reason: String }

struct SnapshotLine: Decodable {
    let event: String, reason: String?, songs, of: Int?

    static func follow(_ pipe: Pipe) -> String? {
        var rest = Data(), reason: String?
        while case let part = pipe.fileHandleForReading.availableData, !part.isEmpty {
            rest.append(part)
            while let end = rest.firstIndex(of: UInt8(ascii: "\n")) {
                let line = try? JSONDecoder().decode(Self.self, from: rest[rest.startIndex..<end])
                rest = Data(rest[(end + 1)...])
                guard let line else { continue }
                reason = line.reason ?? reason
                if line.event == "read", let songs = line.songs, let all = line.of { DispatchQueue.main.async { FirstNews.shared.count(songs, all) } }
            }
        }
        return reason
    }
}

enum FirstCatalog {
    static func take(_ found: Result<LibrarySource, Error>, _ data: URL, saves: Bool) throws -> LibrarySource {
        if case .failure = found {
            if saves { try? FileManager.default.removeItem(at: data.appendingPathComponent("catalog.source.json")) }
            return LibrarySource(tracks: [], lists: [], facts: TrackTable([:]))
        }
        return try found.get()
    }
}

struct FirstWindow: View {
    let lib: Library
    @ObservedObject var news = FirstNews.shared
    @State private var over = false

    static func shows(_ lib: Library) -> Bool { lib.folder == "all" && lib.tracks.count == 0 }

    private struct Words { let title, text: String; var again = false, songs = true }
    private var words: Words {
        switch (news.phase, news.home.state) {
        case (.reading, _): Words(title: "Reading your Rekordbox library", text: news.songs[1] > 0 ? "\(news.songs[0].formatted()) of \(trackCount(news.songs[1]))" : "The first time takes a moment. Rekordbox stays as it is.", songs: false)
        case (_, .away): Words(title: "“\(news.home.drive)” is not connected", text: "Your Rekordbox library is on it. Connect the drive to see it here.")
        case (_, .lost): Words(title: "Your Rekordbox library has moved", text: "Open it once in Rekordbox, then come back.")
        case (.failed(let why), .here): Words(title: "The Rekordbox library could not be read", text: why.isEmpty ? "Nothing in it was changed. Open it in Rekordbox once, then try again." : why, again: true)
        case (_, .old): Words(title: "This library is from Rekordbox 5", text: "Open it once in Rekordbox 6 or 7. Or add tracks from Finder.")
        case (_, .none): Words(title: "No Rekordbox library on this Mac", text: "Drop tracks or folders here. They work without Rekordbox.")
        default: Words(title: "No tracks yet", text: "Your Rekordbox library is empty. Drop tracks or folders here.")
        }
    }

    var body: some View {
        let words = words
        VStack(spacing: 14) {
            if news.phase == .reading { ProgressView().controlSize(.small).tint(Theme.secondary).padding(.bottom, 4) }
            Text(words.title).font(Theme.brand(20)).accessibilityAddTraits(.isHeader)
            Text(words.text).monospacedDigit().foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                if words.again { Button { LibraryRefresh.shared?.check(asked: true) } label: { Text("Try again").outline(true) } }
                if words.songs { Button { lib.chooseSongs(.collection) } label: { Text("Add tracks…").outline(!words.again) } }
            }.padding(.top, 8)
        }
        .multilineTextAlignment(.center).frame(maxWidth: 440).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .overlay { Rectangle().strokeBorder(Theme.ink).opacity(over ? 1 : 0).allowsHitTesting(false) }
        .dropDestination(for: SongDrop.self) { items, _ in lib.take(items, on: "all") } isTargeted: { over = $0 }
        .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didMountNotification)) { _ in
            news.look()
            LibraryRefresh.shared?.check()
        }
    }
}

struct BrokenWindow: View {
    let reason: String
    var body: some View {
        VStack(spacing: 14) {
            Text("NU CRATE could not open its data").font(Theme.brand(20))
            Text(reason).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                Button { NSWorkspace.shared.activateFileViewerSelecting([Edition.data]) } label: { Text("Show in Finder").outline() }
                Button { NSApp.terminate(nil) } label: { Text("Quit").outline(true) }
            }.padding(.top, 8)
        }
        .font(.system(size: 13.5)).multilineTextAlignment(.center).frame(maxWidth: 440).padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).preferredColorScheme(.dark)
    }
}
