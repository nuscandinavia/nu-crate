import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_stick_returns")
private func stickReturns(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

enum ImportKind: String, CaseIterable, Identifiable {
    case sets, ratings, colors, recordings, cues

    static let main = "studio.instant"
    static var on: Bool { UserDefaults.standard.object(forKey: main) as? Bool ?? true }

    var id: String { rawValue }
    var key: String { Self.main + "." + rawValue }
    var usual: Bool { self != .cues }
    var wanted: Bool { Self.on && (UserDefaults.standard.object(forKey: key) as? Bool ?? usual) }
    var field: String? { [.ratings: "rating", .colors: "color", .cues: "cues"][self] }
    var name: String {
        switch self {
        case .sets: "Play history"
        case .ratings: "Ratings"
        case .colors: "Track colors"
        case .recordings: "Recordings"
        case .cues: "Cues"
        }
    }
    func words(_ n: Int) -> String {
        switch self {
        case .sets: count(n, "set")
        case .ratings: count(n, "rating")
        case .colors: count(n, "color")
        case .recordings: count(n, "recording")
        case .cues: "cues on " + count(n, "track")
        }
    }
}

struct StickEdit: Decodable {
    struct Cues: Decodable {
        let hot: [String: Double], memory: [Double], pinkHot: [String], pinkMemory: [Double]
        let manualColors: [String: Bool], cueColors: CueColors, loops: CueLoops
    }
    let id: String
    let rating, color: Int?
    let cues: Cues?

    var kinds: [ImportKind] { (rating == nil ? [] : [.ratings]) + (color == nil ? [] : [.colors]) + (cues == nil ? [] : [.cues]) }
    var action: String { "Instant Import · " + [rating.map { _ in "Rating" }, color.map { _ in "Color" }, cues.map { _ in "Cues" }].compactMap { $0 }.joined(separator: " · ") }

    func put(on song: inout Song) {
        if let rating { song.rating = rating }
        if let color {
            song.color = color
            song.style = nil
        }
        if let cues {
            (song.hot, song.memory, song.pinkHot, song.pinkMemory) = (cues.hot, cues.memory, cues.pinkHot, cues.pinkMemory)
            song.manualColors = cues.manualColors.isEmpty ? nil : cues.manualColors
            song.cueColors = cues.cueColors.saved
            song.setLoops(cues.loops)
            song.follow()
        }
    }
}

@MainActor final class InstantImport: ObservableObject {
    struct Visit: Encodable, Sendable { let destination: String, usbIdentity: String?, record: String, cues: Bool }
    struct Handled: Encodable, Sendable { let record, key, token: String, fields: [String] }
    struct Fetch: Encodable, Sendable { let destination, folder, record: String, go: Bool }
    struct Last: Codable, Equatable {
        let name: String, at: Date
        var counts: [String: Int]
        var words: String { InstantImport.list(ImportKind.allCases.compactMap { kind in counts[kind.rawValue].map { (kind, $0) } }) }
    }
    struct Copying: Equatable { let name: String; var part = 0.0 }
    private struct Made: Decodable {
        struct File: Decodable { let path: String, at, seconds: Double? }
        struct Left: Decodable { let name, why: String }
        let made: [File], left: [Left]
    }
    private struct Found: Sendable {
        let key, token: String, rows: Data, ids: [String]
        init?(_ data: Data) {
            guard let all = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let key = all["key"] as? String, let token = all["token"] as? String,
                  let songs = all["songs"] as? [[String: Any]], let rows = try? JSONSerialization.data(withJSONObject: songs) else { return nil }
            (self.key, self.token, self.rows, ids) = (key, token, rows, songs.compactMap { $0["content"] as? String })
        }
    }
    private struct Own: Encodable {
        let path: String, rating, color: Int, duration: Double
        let hot: [String: Double], memory: [Double], pinkHot: [String], pinkMemory: [Double]
        let manualColors: [String: Bool], cueColors: CueColors, loops: CueLoops
        init(_ song: Song) {
            (path, rating, color, duration) = (song.path, song.rating, song.color, song.duration)
            (hot, memory, pinkHot, pinkMemory) = (song.hot, song.memory, song.pinkHot, song.pinkMemory)
            (manualColors, cueColors, loops) = (song.manualColors ?? [:], song.cueColors ?? CueColors(), song.loops)
        }
    }
    private struct Answer: Decodable { let songs: [StickEdit] }
    private struct Trip { let id = UUID().uuidString; var name: String; var counts = [ImportKind: Int](); var back = false; var telling: DispatchWorkItem? }

    static let lastKey = "studio.instant.last"
    @Published private(set) var copying: Copying?
    @Published private(set) var last: Last?
    @Published private(set) var problem = ""
    var read: @Sendable (Visit) throws -> Data = { try ExportTool.run(["--returns"], job: $0) }
    var settle: @Sendable (Handled) -> Void = { _ = try? ExportTool.run(["--returned"], job: $0) }
    var fetch: @Sendable (Fetch, ExportLine, @escaping @Sendable (ExportProgress) -> Void) async throws -> Data = { job, line, report in
        try await ExportTool.follow(["--tapes"], job, line) { if let step = try? JSONDecoder().decode(ExportProgress.self, from: $0) { report(step) } }
    }
    private weak var past: PlayHistory?
    private var met = Set<String>(), trips = [String: Trip](), lines = [String: ExportLine](), places = [String: String]()
    private let queue = DispatchQueue(label: "local.nu.studio.instant", qos: .userInitiated)

    init(_ past: PlayHistory) {
        self.past = past
        last = UserDefaults.standard.data(forKey: Self.lastKey).flatMap { try? JSONDecoder().decode(Last.self, from: $0) }
    }

    nonisolated static func list(_ counts: [(ImportKind, Int)]) -> String {
        counts.map { $0.words($1) }.formatted(.list(type: .and).locale(Locale(identifier: "en_US")))
    }
    static func helped(_ root: URL) -> Bool {
        return false
    }

    nonisolated private static func played(_ root: URL) -> Bool {
        (try? FileManager.default.contentsOfDirectory(atPath: root.path))?.contains { name in ["PIONEER", ".PIONEER", "SESSIONS"].contains { name.uppercased().hasPrefix($0) } } ?? true
    }

    func meet(_ roots: [URL]) {
        for root in roots where ImportKind.on && met.insert(root.path).inserted { look(root) }
    }

    func look(_ root: URL, after wait: Double = 1, left: Int = 3) {
        guard past?.lib?.saves == true, lines[root.path] == nil else { return }
        let trip = Trip(name: root.lastPathComponent)
        trips[root.path] = trip
        places[UsbVolume.real(root).path] = root.path
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in self?.start(root, trip.id, left) }
    }

    private func here(_ root: URL, _ trip: String) -> Bool { trips[root.path]?.id == trip }

    private func start(_ root: URL, _ trip: String, _ left: Int) {
        guard let lib = past?.lib, here(root, trip) else { return }
        guard !lib.exportBusy else { return DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.start(root, trip, left) } }
        let own = Self.helped(root), fields = ImportKind.allCases.filter { $0.wanted && ($0 == .cues || !own) }.compactMap(\.field)
        guard !fields.isEmpty else { return copy(root, trip) }
        let record = UsbKeep.root.path
        queue.async { [weak self, read] in
            let real = UsbVolume.real(root)
            guard Self.played(real) else { return }
            let data = try? read(Visit(destination: real.path, usbIdentity: nil, record: record, cues: fields.contains("cues")))
            let found = data.flatMap(Found.init), stop = found == nil ? data.flatMap { try? JSONDecoder().decode(UsbStop.self, from: $0) } : nil
            DispatchQueue.main.async {
                guard let self, self.here(root, trip) else { return }
                if let found { return self.weigh(found, fields, root, trip) }
                guard stop?.kind != "away", FileManager.default.fileExists(atPath: root.path) else { return }
                if stop?.kind == "open" { UsbMend.look(lib) }
                if left > 1, stop == nil || stop?.kind != nil { return DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.start(root, trip, left - 1) } }
                self.problem = root.lastPathComponent + (stop.map { ": " + ($0.errorDescription ?? $0.error) } ?? " could not be read.")
                self.copy(root, trip)
            }
        }
    }

    private func weigh(_ found: Found, _ fields: [String], _ root: URL, _ trip: String) {
        guard let lib = past?.lib else { return }
        let songs = Dictionary(found.ids.compactMap { id in lib.tracks[id].map { (id, $0) } }, uniquingKeysWith: { a, _ in a }), file = lib.data.appendingPathComponent("smart.json").path
        queue.async { [weak self, settle] in
            let edits = Self.rules(found.rows, songs, fields, file)
            DispatchQueue.main.async {
                guard let self, self.here(root, trip) else { return }
                guard songs.allSatisfy({ lib.tracks[$0.key] == $0.value }) else { return self.weigh(found, fields, root, trip) }
                self.problem = ""
                guard let edits else { return self.copy(root, trip) }
                guard let step = lib.bringHome(edits) else { return }
                if !step.isEmpty {
                    self.past?.remember(wide: true, trip: trip) { $0.lib?.takeBack(step); return true }
                    let changed = Set(step.map(\.original.id))
                    for kind in ImportKind.allCases {
                        self.count(root.path, kind, edits.count { changed.contains($0.id) && $0.kinds.contains(kind) }, back: true)
                    }
                }
                let done = Handled(record: UsbKeep.root.path, key: found.key, token: found.token, fields: fields)
                self.queue.async { settle(done) }
                self.copy(root, trip)
            }
        }
    }

    nonisolated private static func rules(_ rows: Data, _ songs: [String: Song], _ fields: [String], _ file: String) -> [StickEdit]? {
        guard let own = try? JSONEncoder().encode(songs.mapValues(Own.init)), let path = try? JSONEncoder().encode(file),
              let kinds = try? JSONEncoder().encode(Dictionary(uniqueKeysWithValues: fields.map { ($0, true) })) else { return nil }
        let ask = Data(#"{"file":"#.utf8) + path + Data(#","kinds":"#.utf8) + kinds + Data(#","rows":"#.utf8) + rows + Data(#","songs":"#.utf8) + own + Data("}".utf8)
        let found = ask.withUnsafeBytes { bytes in kernelAnswer { stickReturns(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }
        return found.flatMap { try? JSONDecoder().decode(Answer.self, from: $0) }?.songs
    }

    private func copy(_ root: URL, _ trip: String) {
        guard ImportKind.recordings.wanted, !Self.helped(root), here(root, trip), lines[root.path] == nil else { return }
        let line = ExportLine(), name = root.lastPathComponent, job = Fetch(destination: UsbVolume.real(root).path, folder: Recorder.folder.path, record: UsbKeep.root.path, go: true)
        lines[root.path] = line
        Task { [weak self, fetch] in
            let last = try? await fetch(job, line) { step in
                Task { @MainActor in
                    guard let self, self.lines[root.path] === line, step.total > 0 else { return }
                    self.copying = Copying(name: name, part: step.part)
                }
            }
            guard let self else { return }
            if self.lines[root.path] === line { self.lines[root.path] = nil }
            self.copying = nil
            if let stop = last.flatMap({ try? JSONDecoder().decode(UsbStop.self, from: $0) }), ["room", "folder"].contains(stop.kind) {
                self.past?.lib?.message = "The recordings on \(name) are not here yet. " + (stop.errorDescription ?? stop.error)
            }
            guard let made = last.flatMap({ try? JSONDecoder().decode(Made.self, from: $0) }) else { return }
            for file in made.made {
                guard let at = file.at, let seconds = file.seconds, seconds > 0 else { continue }
                self.past?.change(PlayHistory.recordings, ["recording": ["keep": ["parts": [file.path], "at": at, "seconds": seconds, "songs": [Any](), "away": true]]])
            }
            if !made.made.isEmpty { self.past?.refresh() }
            self.count(root.path, .recordings, made.made.count, back: false)
            if let lost = made.left.first(where: { $0.why == "This recording could not be read" }) { self.problem = "\(name): \((lost.name as NSString).lastPathComponent) could not be read." }
        }
    }

    func cancel() { lines.values.forEach { $0.cancel() } }
    func leaving(_ root: URL) { lines[root.path]?.cancel() }
    func gone(_ root: URL) {
        leaving(root)
        met.remove(root.path)
        trips[root.path]?.telling?.perform()
        trips[root.path] = nil
        places = places.filter { $0.value != root.path }
    }

    func trip(_ root: String, _ name: String) -> String {
        let root = places[root] ?? root
        if trips[root] == nil { trips[root] = Trip(name: name) }
        return trips[root]!.id
    }

    func count(_ root: String, _ kind: ImportKind, _ n: Int, back: Bool) {
        let root = places[root] ?? root
        guard n > 0, var trip = trips[root] else { return }
        trip.counts[kind, default: 0] += n
        trip.back = trip.back || back
        trip.telling?.cancel()
        let telling = DispatchWorkItem { [weak self] in self?.tell(root) }
        trip.telling = telling
        trips[root] = trip
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6, execute: telling)
    }

    private func tell(_ root: String) {
        guard let trip = trips[root], !trip.counts.isEmpty else { return }
        let counts = ImportKind.allCases.compactMap { kind in trip.counts[kind].map { (kind, $0) } }
        past?.lib?.hint("\(trip.name): \(Self.list(counts)).\(trip.back ? " ⌘Z undoes it." : "")")
        var next = Last(name: trip.name, at: Date(), counts: Dictionary(uniqueKeysWithValues: counts.map { ($0.rawValue, $1) }))
        if let last, last.name == next.name, next.at.timeIntervalSince(last.at) < 3600 { next.counts.merge(last.counts, uniquingKeysWith: +) }
        last = next
        if past?.lib?.saves == true, let data = try? JSONEncoder().encode(next) { UserDefaults.standard.set(data, forKey: Self.lastKey) }
        trips[root]?.counts = [:]
        trips[root]?.back = false
        trips[root]?.telling = nil
    }
}

struct InstantImportStatus: View {
    @ObservedObject var model: InstantImport

    var body: some View {
        if let copying = model.copying {
            HStack(spacing: 9) {
                AnalysisRing(value: copying.part)
                Text("Copying recording").foregroundStyle(Theme.tertiary)
                Button { model.cancel() } label: {
                    Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.secondary).frame(width: 26, height: 32).contentShape(Rectangle())
                }.accessibilityLabel("Stop copying")
            }
            .font(.system(size: 13)).fixedSize().padding(.leading, 12).padding(.trailing, 4).frame(height: 32)
            .overlay(Capsule(style: .circular).strokeBorder(Color(white: 0.26)).allowsHitTesting(false))
            .accessibilityElement(children: .contain).accessibilityLabel("Copying a recording from \(copying.name)").accessibilityValue(copying.part.formatted(.percent.precision(.fractionLength(0))))
        }
    }
}

struct InstantImportSettings: View, SettingsPane {
    @ObservedObject var model: InstantImport
    @AppStorage(ImportKind.main) private var on = true
    @AppStorage(ImportKind.cues.key) private var cues = ImportKind.cues.usual

    private var line: String {
        if !model.problem.isEmpty { return model.problem }
        guard let last = model.last else { return "" }
        return "Last import · \(last.name), \(last.at.formatted(.dateTime.day().month(.wide).hour().minute())) · \(last.words)"
    }

    var body: some View {
        HStack(spacing: 14) {
            Text("Instant Import").font(Theme.brand(16)).accessibilityHidden(true)
            Spacer()
            Toggle("Instant Import", isOn: $on).toggleStyle(.switch).labelsHidden()
        }
        note("Automatic on USB connection · selected data only")
        HStack(alignment: .top, spacing: 10) {
            ForEach(ImportKind.allCases) { ImportCard(kind: $0) }
        }
        .padding(.top, 10).disabled(!on).opacity(on ? 1 : 0.5).accessibilityElement(children: .contain).accessibilityLabel("What is imported")
        VStack(alignment: .leading, spacing: 4) {
            note(cues ? "Cue and loop edits from the player applied" : "Prepared cues unchanged")
            note("Conflicts · edits in NU CRATE take priority · USB read-only")
            if !line.isEmpty { note(line).monospacedDigit() }
        }.padding(.top, 10).opacity(on ? 1 : 0.5)
    }
}

private struct ImportCard: View {
    let kind: ImportKind
    @AppStorage private var on: Bool
    @State private var hover = false
    @Environment(\.isEnabled) private var enabled

    init(kind: ImportKind) {
        self.kind = kind
        _on = AppStorage(wrappedValue: kind.usual, kind.key)
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        Button { on.toggle() } label: {
            VStack(alignment: .leading, spacing: 8) {
                ImportSketch(kind: kind).opacity(on ? 1 : 0.35).frame(maxWidth: .infinity).frame(height: 64).clipShape(shape)
                    .overlay(shape.strokeBorder(on ? Theme.ink : hover && enabled ? Theme.tertiary : Theme.faint, lineWidth: on ? 1.5 : 1))
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: on ? "checkmark.square.fill" : "square").font(.system(size: 14)).foregroundStyle(on ? Theme.ink : Theme.tertiary)
                    Text(kind.name).font(Theme.text(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Theme.ink : Theme.secondary).lineLimit(1).fixedSize()
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.contentShape(Rectangle()).animation(SceneMotion.light, value: on)
        }
        .buttonStyle(SettingsPress()).onHover { hover = $0 }
        .accessibilityElement(children: .ignore).accessibilityLabel(kind.name).accessibilityValue(on ? "On" : "Off").accessibilityAddTraits([.isButton, .isToggle])
        .accessibilityAction { on.toggle() }
    }
}

struct ImportSketch: View {
    let kind: ImportKind

    private static func level(_ n: Int, _ seed: Double) -> Double {
        let x = Double(n)
        return min(1, 0.3 + 0.35 * abs(sin(x * 0.61 + seed)) + 0.35 * abs(sin(x * 1.37 + seed * 2.1)))
    }

    var body: some View {
        Canvas { g, size in
            let mid = size.height / 2
            func bar(_ x: Double, _ y: Double, _ wide: Double, _ tall: Double, _ white: Double) {
                g.fill(Path(roundedRect: CGRect(x: x, y: y - tall / 2, width: wide, height: tall), cornerRadius: min(wide, tall) / 2), with: .color(Color(white: white)))
            }
            func wave(_ from: Double, _ to: Double, _ middle: Double, _ tall: Double, _ seed: Double, _ white: (Double) -> Double) {
                for n in 0..<Int((to - from) / 4) {
                    let x = from + Double(n) * 4
                    bar(x, middle, 2.5, max(2.5, tall * Self.level(n, seed)), white(x))
                }
            }
            switch kind {
            case .sets:
                for n in 0..<3 {
                    let y = mid + Double(n - 1) * 15
                    if n < 2 { bar(20.25, y + 7.5, 1.5, 15, 0.32) }
                    g.fill(Path(ellipseIn: CGRect(x: 17.5, y: y - 3.5, width: 7, height: 7)), with: .color(Color(white: n == 2 ? 0.96 : 0.55)))
                    bar(34, y, [46, 34, 52][n], 4, n == 2 ? 0.96 : 0.55)
                }
            case .ratings:
                for n in 0..<5 {
                    let x: Double = Double(size.width) / 2 - 46 + Double(n) * 19
                    var star = g.resolve(Image(systemName: "star.fill"))
                    star.shading = .color(Color(white: n < 4 ? 0.96 : 0.28))
                    g.draw(star, in: CGRect(x: x, y: mid - 8, width: 16, height: 15.5))
                }
            case .colors:
                for (n, color) in [6, 1, 5].enumerated() {
                    let y = mid + Double(n - 1) * 15
                    g.fill(Path(roundedRect: CGRect(x: 18, y: y - 5, width: 10, height: 10), cornerRadius: 3), with: .color(TrackPalette.colors[color]))
                    bar(36, y, [50, 38, 44][n], 4, 0.55)
                }
            case .recordings:
                let ring = Path(ellipseIn: CGRect(x: 15, y: mid - 8, width: 16, height: 16))
                g.stroke(ring, with: .color(Color(white: 0.96)), lineWidth: 1.5)
                g.fill(Path(ellipseIn: CGRect(x: 19, y: mid - 4, width: 8, height: 8)), with: .color(Color(white: 0.96)))
                wave(40, size.width - 13, mid, 30, 1.3) { _ in 0.7 }
            case .cues:
                let marks = [0.16, 0.44, 0.74].map { size.width * $0 }
                wave(14, size.width - 13, mid + 9, 24, 0.4) { _ in 0.45 }
                for (n, x) in marks.enumerated() {
                    g.fill(Path(CGRect(x: x, y: 12, width: 1.5, height: size.height - 22)), with: .color(Color(white: 0.96)))
                    g.fill(Path(roundedRect: CGRect(x: x, y: 10, width: 14, height: 13), cornerRadii: .init(topLeading: 0, bottomLeading: 0, bottomTrailing: 3, topTrailing: 3)), with: .color(Color(white: 0.96)))
                    g.draw(Text(["A", "B", "C"][n]).font(.system(size: 9.5, weight: .bold)).foregroundStyle(.black), at: CGPoint(x: x + 7.2, y: 16.5))
                }
            }
        }.background(Theme.paper).accessibilityHidden(true)
    }
}
