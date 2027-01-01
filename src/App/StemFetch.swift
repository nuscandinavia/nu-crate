import Network
import StudioKit
import SwiftUI

@_silgen_name("nu_studio_model_next")
private func modelNext(_ flags: UInt32, _ tries: UInt32, _ since: Double) -> Double

@MainActor final class StemFetch: ObservableObject {
    enum Rest: Equatable { case soon, offline, costly }
    struct Link: Equatable, Sendable { var online = true, costly = false }
    typealias Watch = (@escaping @Sendable (Link) -> Void) -> () -> Void

    static var shared = StemFetch()
    static let license = URL(string: "https://github.com/adefossez/demucs#license")!
    nonisolated static let megabytes = 84, name = "Audio model", key = "studio.audio.model"
    nonisolated static let previews = CommandLine.arguments.contains { ["--preview", "--check-studio"].contains($0) }
    @Published private(set) var progress: Double?
    @Published private(set) var issue: String?
    @Published private(set) var here = StemModel.demucs.missing == nil
    @Published private(set) var rest: Rest?
    @Published private(set) var again = false
    private let engine: URL?, target: URL, live: Bool, pace: Double
    private let saved: UserDefaults
    private let ready: () -> Bool, watch: Watch
    private var process: Process?
    private var pending: Task<Void, Never>?
    private var unwatch: (() -> Void)?
    private var link: Link?
    private var asked = false, returned = false, spent = false
    private var tries: UInt32 = 0, failed = ContinuousClock.now

    private struct Event: Decodable {
        var progress: Double?, done: Bool?, failure: String?, last: Bool?
    }

    init(progress: Double? = nil, issue: String? = nil, rest: Rest? = nil, again: Bool = false, here: Bool? = nil,
         engine: URL? = previews ? nil : studioHelper("Kernel/target/release/studio_engine"), target: URL = studioURL("Data/Models/955717e8-8726e21a.th"),
         live: Bool = !previews, pace: Double = 1, saved: UserDefaults = .standard, watch: @escaping Watch = StemFetch.network,
         ready: @escaping () -> Bool = { StemModel.demucs.missing == nil }) {
        (self.engine, self.target, self.live, self.pace, self.saved, self.watch, self.ready) = (engine, target, live, pace, saved, watch, ready)
        (self.progress, self.issue, self.rest, self.again) = (progress, issue, rest, again)
        if let here { self.here = here }
    }

    var wanted: Bool { saved.object(forKey: Self.key) as? Bool ?? true }

    func follow() {
        guard live, AnalysisEngine.included, !here, wanted, unwatch == nil else { return }
        if process == nil, issue == nil { rest = .soon }
        unwatch = watch { [weak self] link in Task { @MainActor in self?.moved(link) } }
    }

    func start() {
        guard AnalysisEngine.included, process == nil, !here else { return }
        saved.set(true, forKey: Self.key)
        (asked, spent, tries) = (true, false, 0)
        look()
        follow()
    }

    func cancel() {
        saved.set(false, forKey: Self.key)
        let running = process != nil
        halt(drop: true)
        unfollow()
        (issue, again, tries, spent) = (nil, false, 0, false)
        guard !running, live else { return }
        let part = target.deletingPathExtension().appendingPathExtension("part")
        Task.detached(priority: .utility) { try? FileManager.default.removeItem(at: part) }
    }

    nonisolated static func network(_ tell: @escaping @Sendable (Link) -> Void) -> () -> Void {
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { tell(Link(online: $0.status == .satisfied, costly: $0.isExpensive || $0.isConstrained)) }
        monitor.start(queue: .global(qos: .utility))
        return { monitor.cancel() }
    }

    private func moved(_ next: Link) {
        guard unwatch != nil, next != link else { return }
        if let link, !link.online || link.costly, next.online, !next.costly { returned = true }
        link = next
        look(after: 2)
    }

    private func look(after wait: Double) {
        pending?.cancel()
        pending = Task { [weak self, pace] in
            try? await Task.sleep(for: .seconds(wait * pace))
            if !Task.isCancelled { self?.look() }
        }
    }

    private func look() {
        pending?.cancel()
        pending = nil
        if process == nil, ready() { return land() }
        let facts = [AnalysisEngine.included, here, process != nil, !wanted, asked, link?.online == true, link?.costly == true, returned, spent]
        let since = (ContinuousClock.now - failed) / .seconds(1) / pace
        let next = modelNext(facts.enumerated().reduce(0) { $1.element ? $0 | 1 << UInt32($1.offset) : $0 }, tries, since)
        rest = next == -2 ? .offline : next == -3 ? .costly : next > 0 && issue == nil ? .soon : nil
        again = next > 0
        if next == 0 { run() } else if next > 0 { look(after: next) } else if next < -1 {
            halt(drop: false)
            issue = nil
        }
    }

    private func run() {
        guard let engine else { return fail("Download failed to start") }
        let task = Process(), output = Pipe.sealed, input = Pipe.sealed
        task.executableURL = engine
        task.arguments = ["fetch", studioURL("Analyse/models").path, target.path]
        task.standardInput = input
        task.standardOutput = output
        task.standardError = FileHandle.nullDevice
        task.qualityOfService = .utility
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        do { try task.run() } catch { return fail("Download failed to start") }
        (process, progress, issue, rest) = (task, 0, nil, nil)
        let lines = output.fileHandleForReading
        Task.detached(priority: .utility) { [weak self] in
            var end = Event(failure: "Download interrupted"), shown = -1
            do {
                for try await line in lines.bytes.lines {
                    guard let event = try? JSONDecoder().decode(Event.self, from: Data(line.utf8)) else { continue }
                    guard let value = event.progress else { end = event; continue }
                    guard Int(value * 100) != shown else { continue }
                    shown = Int(value * 100)
                    await self?.show(value, of: task)
                }
            } catch {}
            await self?.finish(task, end)
        }
    }

    private func show(_ value: Double, of task: Process) { if process === task { progress = value } }

    private func halt(drop: Bool) {
        pending?.cancel()
        if let line = (process?.standardInput as? Pipe)?.fileHandleForWriting {
            if drop { try? line.write(contentsOf: Data("drop\n".utf8)) }
            try? line.close()
        }
        (process, progress, asked) = (nil, nil, false)
    }

    private func finish(_ task: Process, _ end: Event) {
        guard process === task else { return }
        (process, progress) = (nil, nil)
        if end.done == true, ready() { land() } else { fail(end.failure ?? "Demucs installation failed", last: end.done == true || end.last == true) }
    }

    private func fail(_ why: String, last: Bool = false) {
        (issue, asked, returned, spent, failed) = (why, false, false, last, .now)
        tries += 1
        if live, link != nil { look() }
    }

    private func land() {
        (here, issue, again, asked) = (true, nil, false, false)
        unfollow()
        UserDefaults.standard.set(StemModel.demucs.rawValue, forKey: StemModel.key)
        Stems.shared.arrived()
    }

    private func unfollow() {
        pending?.cancel()
        unwatch?()
        (pending, unwatch, link, rest, returned) = (nil, nil, nil, nil, false)
    }

    var brief: String {
        if here { return "Demucs · drums, bass, vocals" }
        if progress != nil || rest == .soon { return "Background download" }
        if rest == .offline { return "Waiting for internet" }
        if rest == .costly { return "Paused on personal hotspot and in Low Data Mode" }
        if let issue { return "\(issue) · \(again ? "retries automatically" : "retries at next launch")" }
        return "Higher cue precision · stems on every deck"
    }
    var words: String {
        let meanwhile = "Spleeter until then"
        if here { return "Demucs · drums, bass, vocals · used for cue placement and stems" }
        if progress != nil || rest == .soon { return "Demucs · higher cue precision, stems · \(Self.megabytes) MB background download · \(meanwhile)" }
        if rest == .offline { return "Demucs · \(Self.megabytes) MB · waiting for internet · \(meanwhile)" }
        if rest == .costly { return "Demucs · \(Self.megabytes) MB · paused on personal hotspot and in Low Data Mode · \(meanwhile)" }
        if let issue { return "\(issue) · \(again ? "retries automatically" : "retries at next launch") · \(meanwhile)" }
        return "Demucs · drums, bass, vocals · higher cue precision, stems on the decks · without it: Spleeter, included"
    }
}

struct StemOffer: View {
    @ObservedObject var fetch = StemFetch.shared
    var intro = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 14) {
                Text(intro ? StemFetch.name.uppercased() : StemFetch.name).font(Theme.brand(16)).accessibilityLabel(StemFetch.name)
                Spacer(minLength: 0)
                StemState(fetch: fetch)
            }.frame(minHeight: 32)
            Text(intro ? fetch.brief : fetch.words).font(Theme.text(13)).foregroundStyle(fetch.issue == nil ? Theme.tertiary : Theme.secondary).fixedSize(horizontal: false, vertical: true)
            StemSource()
        }.buttonStyle(.plain)
    }
}

struct StemState: View {
    @ObservedObject var fetch: StemFetch

    var body: some View {
        if fetch.here {
            Label("Installed", systemImage: "checkmark").font(Theme.text(13, .medium)).foregroundStyle(Theme.ink)
        } else {
            let idle = fetch.rest == .offline || fetch.rest == .soon
            if idle { Text(fetch.rest == .soon ? "Starting" : "Waiting for a connection").foregroundStyle(Theme.tertiary) }
            if fetch.progress != nil || fetch.rest != nil || fetch.issue != nil {
                Button { fetch.cancel() } label: { if idle { Text("Cancel").outline() } else { Text("Cancel").foregroundStyle(Theme.secondary) } }.accessibilityLabel("Cancel the download")
            }
            if let progress = fetch.progress {
                let share = "\(Int((progress * 100).rounded(.down)))%"
                Text("Downloading \(share)").monospacedDigit().fontWeight(.medium).background(alignment: .leading) { StemFill(progress: progress) }.outline()
                    .accessibilityLabel("Downloading Demucs").accessibilityValue(share)
            } else if fetch.issue != nil {
                Button { fetch.start() } label: { Text("Try again").fontWeight(.medium).outline() }.accessibilityLabel("Try the Demucs download again")
            } else if !idle {
                Button { fetch.start() } label: { Text(fetch.rest == .costly ? "Download now" : "Download Demucs, \(StemFetch.megabytes) MB").fontWeight(.medium).outline() }
                    .accessibilityLabel(fetch.rest == .costly ? "Download Demucs now" : "Download Demucs, \(StemFetch.megabytes) megabytes")
            }
        }
    }
}

struct StemSource: View {
    @Environment(\.openURL) private var open

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text("Source: Meta, verified · no explicit license for the model weights").fixedSize(horizontal: false, vertical: true)
            Button { open(StemFetch.license) } label: { Text("License").underline() }
                .fixedSize().help("Code: MIT License · weights: see the author’s note").accessibilityLabel("License of Demucs")
        }.font(Theme.text(12)).foregroundStyle(Theme.tertiary)
    }
}

private struct StemFill: View {
    let progress: Double

    var body: some View {
        GeometryReader { area in
            Capsule().fill(Theme.faint).frame(width: (area.size.width + 24) * min(max(progress, 0), 1), height: 28).offset(x: -12, y: area.size.height / 2 - 14)
        }.accessibilityHidden(true)
    }
}
