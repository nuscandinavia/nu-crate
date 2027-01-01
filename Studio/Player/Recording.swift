import AppKit
import Combine

struct RecordingResult: Decodable, Equatable {
    var path: String
    let parts: [String]
    let seconds, peak, lost: Double
    let tracks, cause: Int
    let audio, lists: Bool
    let confirmed: Double
    var saved: Bool { cause == 0 && audio && lists }
    var warning: String? {
        var notes = [String]()
        if cause == 1 { notes.append("The disk is full.") }
        else if cause != 0 && audio { notes.append("Recording stopped early.") }
        if !audio { notes.append("The audio file may be incomplete.") }
        if !lists { notes.append("The tracklist or cue sheet could not be saved.") }
        return notes.isEmpty ? nil : notes.joined(separator:" ")
    }
    var songs: [RecordedSong]?
    var url: URL { URL(fileURLWithPath:path) }
    var name: String { url.deletingPathExtension().lastPathComponent }
}

struct RecordedSong: Decodable, Equatable {
    let id: String
    let at: Double
    init(from decoder: Decoder) throws {
        var row = try decoder.unkeyedContainer()
        (id, at) = (try row.decode(String.self), try row.decode(Double.self))
    }
}

@MainActor final class Recorder: ObservableObject {
    static let shared = Recorder()
    static let home = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Music/NU CRATE/Recordings")
    static var folder = home
    static var name: String {
        let format = DateFormatter()
        format.locale = Locale(identifier:"en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd HH.mm"
        return "NU CRATE " + format.string(from:Date())
    }

    @Published private(set) var running = false
    @Published private(set) var seconds = 0
    @Published private(set) var level = 0.0
    @Published private(set) var short = false
    @Published var result: RecordingResult?
    var kept: ((RecordingResult, Date) -> Void)?
    var renamed: ((String, String) -> Void)?
    var deleted: ((String, [(from: URL, to: URL)]) -> Void)?
    private var began = Date()
    private var timer: Timer?
    private var core: StudioCore { StudioRack.shared.core }

    static func stamp(_ seconds: Int) -> String {
        let clock = String(format:"%d:%02d", seconds / 60 % 60, seconds % 60)
        return seconds < 3600 ? clock : String(format:"%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }

    func toggle() { running ? stop() : start() }
    func start() {
        guard !running, timer == nil else { return }
        defer { if !running { StudioRack.shared.rest() } }
        do { try StudioRack.shared.prepare() } catch {
            SoundNotes.said.send("Recording needs a sound output.")
            return
        }
        switch tapeStart(core, StudioRack.shared.rate, Self.folder.path, Self.name) {
        case 0: break
        case 1: SoundNotes.said.send("The disk is full. Recording did not start."); return
        case 2: SoundNotes.said.send("NU CRATE is not allowed to write to “\(Self.folder.lastPathComponent)”. Allow it in System Settings › Privacy & Security."); return
        default: SoundNotes.said.send("Recording could not start."); return
        }
        result = nil
        began = Date()
        (seconds, level, short, running) = (0, 0, false, true)
        let timer = Timer(timeInterval:0.1, repeats:true) { [weak self] _ in MainActor.assumeIsolated { self?.look() } }
        RunLoop.main.add(timer, forMode:.common)
        self.timer = timer
    }
    func stop() {
        guard running else { return }
        tapeStop(core)
        running = false
        StudioRack.shared.rest()
    }
    func finish() {
        stop()
        let end = Date().addingTimeInterval(3)
        while state[0] == 1, Date() < end { usleep(10_000) }
        if timer != nil { look() }
    }

    private var state: [Double] {
        var values = [Double](repeating:0, count:9)
        tapeState(core, &values)
        return values
    }
    private func look() {
        let now = state
        if Int(now[2]) != seconds { seconds = Int(now[2]) }
        let loud = running ? max(now[3], now[4]) : 0
        if loud != level { level = loud }
        if running, now[6] < 600, !short {
            short = true
            SoundNotes.said.send("The disk is almost full. About " + (now[6] < 120 ? "1 minute" : "\(Int(now[6] / 60)) minutes") + " of recording left.")
        }
        guard now[0] == 2 else { return }
        timer?.invalidate()
        timer = nil
        let early = running
        running = false
        level = 0
        if early { StudioRack.shared.rest() }
        var bytes = [UInt8](repeating:0, count:16384)
        var size = tapeReport(core, &bytes, bytes.count)
        if size > bytes.count {
            bytes = [UInt8](repeating:0, count:size)
            size = tapeReport(core, &bytes, bytes.count)
        }
        guard size > 0, size <= bytes.count,
              let done = try? JSONDecoder().decode(RecordingResult.self, from:Data(bytes[..<size])) else { return }
        result = done
        kept?(done, began)
        if let warning = done.warning { SoundNotes.said.send(warning) }
    }

    func rename(_ name: String) -> String? {
        guard let result else { return nil }
        var bytes = [UInt8](repeating:0, count:4096)
        let size = tapeRename(result.path, name, &bytes, bytes.count)
        guard size > 0, size <= bytes.count,
              let said = try? JSONDecoder().decode([String: String].self, from:Data(bytes[..<size])) else { return "Could not rename." }
        if let path = said["path"] {
            self.result?.path = path
            renamed?(result.path, path)
            return nil
        }
        return ["taken": "That name is taken.", "empty": "Type a name."][said["error"] ?? ""] ?? "Could not rename."
    }
    func delete() -> String? {
        guard let result else { return nil }
        var bytes = [UInt8](repeating:0, count:65536)
        let size = tapeFiles(result.path, &bytes, bytes.count)
        guard size > 0, size <= bytes.count, let files = try? JSONDecoder().decode([String].self, from:Data(bytes[..<size])) else { return "Could not delete it." }
        var moved = [(from: URL, to: URL)]()
        for path in files {
            let file = URL(fileURLWithPath:path)
            guard let place = Removals.trash(file) else {
                for one in moved { try? FileManager.default.moveItem(at:one.to, to:one.from) }
                return "Could not move it to the Trash."
            }
            moved.append((file, place))
        }
        self.result = nil
        deleted?(result.path, moved)
        return nil
    }
    func reveal() {
        guard let result else { return }
        NSWorkspace.shared.activateFileViewerSelecting([result.url])
    }
}
