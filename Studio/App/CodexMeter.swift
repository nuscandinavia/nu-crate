import SwiftUI
import StudioKit

@_silgen_name("nu_studio_stops")
private func stopsAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct CodexPlan: Codable, Equatable {
    struct Window: Codable, Equatable { let name: String; let used: Double; let minutes, resets: Int }
    let name, plan: String
    let windows: [Window]
    let efforts: [String]
    var pause: String?
}

struct CodexStop: Decodable, Identifiable, Equatable {
    static let off = "local"
    let id, name, detail, figure, room, waiting, tokens, spoken: String
    let part, adds: Double
}

struct CodexCosts: Decodable, Equatable {
    var title = "", hint = "", hold = 0.0, stops = [CodexStop]()
}

@MainActor final class CodexMeter: ObservableObject {
    static let shared = CodexMeter()
    @Published private(set) var costs: CodexCosts
    @Published private(set) var plan: CodexPlan?
    @Published private(set) var absent = false
    var stops: [CodexStop] { costs.stops }
    private var asked = Date.distantPast, asking = false, waiting = 0
    private let tool: URL?
    private let data: String

    private struct Ask: Encodable { let data: String; let ship: Bool; let waiting: Int; let plan: CodexPlan? }
    private struct Answer: Decodable { let state: SecondPass.State; let told: CodexPlan? }
    private static let ship = true

    init(tool: URL? = CommandLine.arguments.contains("--preview") ? nil : studioHelper("Kernel/target/release/studio_review"), data: URL = studioURL("Data")) {
        (self.tool, self.data) = (tool, data.path)
        costs = Self.count(data.path, 0, nil)
    }

    private static func count(_ data: String, _ waiting: Int, _ plan: CodexPlan?) -> CodexCosts {
        guard let ask = try? JSONEncoder().encode(Ask(data: data, ship: ship, waiting: waiting, plan: plan)),
              let found = ask.withUnsafeBytes({ bytes in kernelAnswer { stopsAsk(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return CodexCosts() }
        return (try? JSONDecoder().decode(CodexCosts.self, from: found)) ?? CodexCosts()
    }

    func count(waiting: Int? = nil) {
        if let waiting { self.waiting = waiting }
        let next = Self.count(data, self.waiting, plan)
        if !next.stops.isEmpty, next != costs { costs = next }
    }

    func take(_ told: CodexPlan?, absent: Bool = false) {
        if plan != told { plan = told }
        if self.absent != absent { self.absent = absent }
        count()
    }

    func refresh(after pause: TimeInterval = 0) async {
        guard let tool, !asking, Date().timeIntervalSince(asked) >= pause else { return }
        (asking, asked) = (true, Date())
        defer { asking = false }
        let input = Pipe.sealed
        defer { try? input.fileHandleForWriting.close() }
        var found: Answer?
        try? await ReviewTool.lines(tool, ["second", "state"], input) { line in
            found = try JSONDecoder().decode(Answer.self, from: line)
            try? input.fileHandleForWriting.close()
        }
        if let told = found?.told { take(told) } else { take(found?.state == .away ? plan : nil, absent: true) }
    }
}
