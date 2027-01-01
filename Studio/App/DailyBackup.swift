import AppKit
import StudioKit

@_silgen_name("nu_keep")
private func keepAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

enum Keep {
    struct Answer: Decodable {
        var made: Bool?, name, settings, error: String?
    }
    static let order = "Backups/.restore.json"
    private static let passing = ["studio.loaded", "studio.folder", "studio.heldEdits", "studio.midi.met", "studio.analysis.seconds.", "studio.codex"]
    private static let domain = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName

    static func ask(_ act: String, _ data: URL, name: String = "", settings: String = "") -> Answer {
        let failed = Answer(error: "")
        guard let input = try? JSONSerialization.data(withJSONObject: ["do": act, "data": data.path, "name": name, "settings": settings]),
              let found = input.withUnsafeBytes({ bytes in kernelAnswer { keepAsk(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return failed }
        return (try? JSONDecoder().decode(Answer.self, from: found)) ?? failed
    }
    private static func lasts(_ key: String) -> Bool { key.hasPrefix("studio.") && !passing.contains(where: key.hasPrefix) }

    static func settings() -> String {
        let own = (UserDefaults.standard.persistentDomain(forName: domain) ?? [:]).filter { lasts($0.key) }
        return (try? PropertyListSerialization.data(fromPropertyList: own, format: .xml, options: 0)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
    static func apply(_ settings: String) {
        guard let next = try? PropertyListSerialization.propertyList(from: Data(settings.utf8), format: nil) as? [String: Any] else { return }
        for key in (UserDefaults.standard.persistentDomain(forName: domain) ?? [:]).keys where lasts(key) && next[key] == nil { UserDefaults.standard.removeObject(forKey: key) }
        for (key, value) in next where lasts(key) { UserDefaults.standard.set(value, forKey: key) }
    }
}

struct SettingsBackup {
    let folder: URL
    static let stamp: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd HH.mm.ss"
        return format
    }()

    var all: [(date: Date, url: URL)] {
        let found = (try? FileManager.default.contentsOfDirectory(at: folder.appendingPathComponent("Backups"), includingPropertiesForKeys: nil)) ?? []
        return found.compactMap { url in Self.stamp.date(from: url.lastPathComponent).map { ($0, url) } }.sorted { $0.0 > $1.0 }
    }
    func make(at date: Date = Date()) throws -> URL {
        let name = Self.stamp.string(from: date), answer = Keep.ask("make", folder, name: name, settings: Keep.settings())
        guard answer.made == true else { throw CocoaError(.fileWriteUnknown, userInfo: [NSLocalizedDescriptionKey: answer.error ?? ""]) }
        return folder.appendingPathComponent("Backups/" + name)
    }
    static func when(_ date: Date, _ now: Date = Date()) -> String {
        let days = Calendar.current, time = date.formatted(date: .omitted, time: .shortened)
        if days.isDate(date, inSameDayAs: now) { return "today, " + time }
        if let before = days.date(byAdding: .day, value: -1, to: now), days.isDate(date, inSameDayAs: before) { return "yesterday, " + time }
        let day = Date.FormatStyle.dateTime.month(.abbreviated).day()
        return date.formatted(days.isDate(date, equalTo: now, toGranularity: .year) ? day : day.year()) + ", " + time
    }
}

@MainActor final class DailyBackup: ObservableObject {
    static let shared = DailyBackup()
    @Published private(set) var last: Date?
    @Published private(set) var issue = ""
    private(set) var runs = 0
    private weak var lib: Library?
    private var timer: Timer?, day: NSObjectProtocol?
    private var done = "", busy = false, pause = Date.distantPast
    private let queue = DispatchQueue(label: "local.nu.studio.backup", qos: .utility)

    func start(_ lib: Library, after wait: Double = 8, every pace: Double = 60) {
        self.lib = lib
        (done, pause) = ("", .distantPast)
        if day == nil {
            day = NotificationCenter.default.addObserver(forName: .NSCalendarDayChanged, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.watch(pace, pace) }
            }
        }
        watch(wait, pace)
    }
    private func watch(_ wait: Double, _ pace: Double) {
        timer?.invalidate()
        let next = Timer(fire: Date().addingTimeInterval(wait), interval: pace, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.check() } }
        next.tolerance = pace / 6
        RunLoop.main.add(next, forMode: .common)
        timer = next
    }

    static func calm(_ lib: Library) -> Bool {
        !lib.units.contains { $0.moving || $0.held != nil } && !Recorder.shared.running && !lib.exportBusy && !lib.removals.busy
            && !Publishing.shared.phase.busy && !Publishing.shared.settling && lib.past.send.stage == nil && !lib.upkeep.busy
            && lib.covers?.busy != true && lib.files?.busy != true
    }

    func check(_ now: Date = Date()) {
        guard let lib, !busy else { return }
        let name = SettingsBackup.stamp.string(from: now), today = String(name.prefix(10))
        guard done != today else { timer?.invalidate(); timer = nil; return }
        guard now >= pause, Self.calm(lib) else { return }
        let settings = Keep.settings(), data = lib.data
        busy = true
        queue.async {
            let newest = SettingsBackup(folder: data).all.first
            let answer = newest.map { $0.url.lastPathComponent.hasPrefix(today) } == true ? Keep.Answer(made: false) : Keep.ask("daily", data, name: name, settings: settings)
            let last = SettingsBackup(folder: data).all.first?.date
            DispatchQueue.main.async {
                self.busy = false
                self.runs += 1
                self.last = last
                if let error = answer.error {
                    self.pause = now.addingTimeInterval(600)
                    self.issue = ["Daily backup failed", error, "Automatic retry"].filter { !$0.isEmpty }.joined(separator: " · ")
                } else {
                    (self.done, self.issue) = (today, "")
                }
            }
        }
    }

    func look(_ data: URL) { last = SettingsBackup(folder: data).all.first?.date }

    func save(_ data: URL) {
        do {
            _ = try SettingsBackup(folder: data).make()
            issue = ""
        } catch { issue = "Backup failed · \(error.localizedDescription)" }
        look(data)
    }

    func restore(_ name: String, in lib: Library, _ reload: @MainActor () -> Bool = DailyBackup.relaunch) {
        guard Self.calm(lib), !busy else { return issue = "Unavailable while decks play or tasks run" }
        let answer = Keep.ask("begin", lib.data, name: name)
        guard answer.made == true, reload() else {
            _ = Keep.ask("done", lib.data)
            return issue = "Restore failed" + (answer.error.map { " · " + $0 } ?? "")
        }
    }

    static func relaunch() -> Bool {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return false }
        let next = Process()
        next.executableURL = URL(fileURLWithPath: "/bin/sh")
        next.arguments = ["-c", "while kill -0 \"$0\" 2>/dev/null; do sleep 0.1; done; exec /usr/bin/open \"$1\"", String(getpid()), Bundle.main.bundlePath]
        guard (try? next.run()) != nil else { return false }
        for window in NSApp.windows { window.preventsApplicationTerminationWhenModal = false }
        DispatchQueue.main.async { NSApp.terminate(nil) }
        return true
    }

    static func finish(_ data: URL = studioURL("Data"), _ now: Date = Date()) -> String? {
        guard FileManager.default.fileExists(atPath: data.appendingPathComponent(Keep.order).path) else { return nil }
        let answer = Keep.ask("finish", data, name: SettingsBackup.stamp.string(from: now), settings: Keep.settings())
        if let error = answer.error { return "Restore failed · \(error)" }
        guard let name = answer.name else { return nil }
        if let settings = answer.settings, !settings.isEmpty { Keep.apply(settings) }
        _ = Keep.ask("done", data)
        return SettingsBackup.stamp.date(from: name).map { "Backup restored · \(SettingsBackup.when($0, now))" }
    }
}
