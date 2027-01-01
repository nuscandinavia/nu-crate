import SwiftUI
import StudioKit

enum CodexAsk: String {
    case manual, unsure, always, thorough
    static let key = "studio.codex.ask"
    static var saved: CodexAsk { UserDefaults.standard.string(forKey: key).flatMap(Self.init) ?? usual }
    static let usual = CodexAsk.unsure
    static let current = CodexAsk.manual
    var every: Bool { self == .always || self == .thorough }
}

@MainActor final class CodexLink: ObservableObject {
    enum State: String, Decodable { case unknown, missing, signedOut = "signedout", ready }
    private struct Report: Decodable {
        let state: State
        let account, version: String
        let issue: EditReviewReport.Issue?
    }

    static let shared = CodexLink()
    static let key = "studio.codex"
    static let site = URL(string: "https://openai.com/codex/")!
    static var on: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? used }
    static let used = false
    static var missing: Bool { SecondPass.shared.state == .missing }

    @Published private(set) var state = State.unknown
    @Published private(set) var connecting = false
    @Published private(set) var issue: String?
    @Published private var account = ""
    private var version = "", number = 0, asked = Date.distantPast
    private var lifeline: Pipe?
    private let tool: URL?

    init(tool: URL? = CommandLine.arguments.contains("--preview") ? nil : studioHelper("Kernel/target/release/studio_review")) { self.tool = tool }

    var words: String {
        if connecting { return "Continue in browser" }
        if let issue { return issue }
        switch state {
        case .unknown: return ""
        case .missing: return "Codex not installed"
        case .signedOut: return "Signed out"
        case .ready: return account.isEmpty ? "Connected" : account
        }
    }

    func refresh(after pause: TimeInterval = 0) async {
        guard !connecting, Date().timeIntervalSince(asked) >= pause else { return }
        await ask(["codex"], nil)
    }

    func connect() {
        guard !connecting else { return }
        let input = Pipe.sealed
        (lifeline, connecting, issue) = (input, true, nil)
        Task {
            await ask(["connect"], input)
            (lifeline, connecting) = (nil, false)
            if state == .ready, EditReviews.shared.shelve() { UserDefaults.standard.set(true, forKey: Self.key) }
        }
    }
    func cancel() { try? lifeline?.fileHandleForWriting.close() }

    func show(_ state: State, _ account: String = "", connecting: Bool = false, issue: String? = nil) {
        (self.state, self.account, self.connecting, self.issue) = (state, account, connecting, issue)
    }

    private func ask(_ words: [String], _ input: Pipe?) async {
        guard let tool else { return }
        number += 1
        asked = Date()
        let run = number
        var latest: Report?
        do { try await ReviewTool.lines(tool, words, input) { latest = try JSONDecoder().decode(Report.self, from: $0) } } catch {}
        guard run == number else { return }
        guard let latest else {
            issue = "Codex check failed · retry"
            return
        }
        (state, account, version, issue) = (latest.state, latest.account, latest.version, latest.issue?.text)
    }
}

enum ReviewTool {
    static func lines(_ tool: URL, _ words: [String], _ input: Pipe?, _ take: @escaping @MainActor (Data) throws -> Void) async throws {
        try await Task.detached(priority: .utility) {
            let process = Process(), output = Pipe.sealed, over = AsyncStream<Void> { end in process.terminationHandler = { _ in end.finish() } }
            process.executableURL = tool
            process.arguments = words
            process.standardInput = input ?? FileHandle.nullDevice
            process.standardOutput = output
            process.standardError = FileHandle.nullDevice
            try process.run()
            for try await line in output.fileHandleForReading.bytes.lines { try await take(Data(line.utf8)) }
            for await _ in over {}
            guard process.terminationStatus == 0 else { throw CocoaError(.executableLoad) }
        }.value
    }
}

@MainActor enum SecondOpinion {
    static func analyzed(_ results: [AnalysisResult], in lib: Library) {
        let ask = CodexAsk.current
        guard CodexLink.on, ask != .manual else { return }
        let songs = results.filter { ask.every || !$0.notes.isEmpty }.compactMap { lib.tracks[$0.id] }.filter { !$0.protected }
        guard !songs.isEmpty else { return }
        ReviewQueue.shared.add(songs, in: lib, auto: true)
        EditReviews.shared.soon(songs.count, in: lib)
    }
}
