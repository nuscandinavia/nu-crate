import SwiftUI
import StudioKit

struct UsbDrive: Decodable, Equatable, Identifiable {
    struct Contents: Decodable, Equatable {
        let files: Int
        let more: Bool
        let usedBytes: Int64
        let libraries: [String]
        let closed: Int
    }
    let node, name, hardware: String
    let size: Int64
    let volumes: [String]
    var identity: String?
    var refused: String?
    var nameProblem: String?
    var contents: Contents?
    var id: String { node }
    var about: String { hardware + "   ·   " + size.formatted(.byteCount(style: .file)) }
    var held: String {
        guard let contents, !volumes.isEmpty else { return "Unknown. macOS cannot open this drive." }
        var parts = contents.libraries
        if contents.files > 0 || contents.more { parts.append((contents.more ? "over " : "") + count(contents.files, "file")) }
        if contents.files > 0 { parts.append(contents.usedBytes.formatted(.byteCount(style: .file)) + " used") }
        if contents.closed > 0 { parts.append(count(contents.closed, "partition") + " macOS cannot open") }
        return parts.isEmpty ? "No files" : parts.joined(separator: ", ")
    }
}

enum UsbFormat: String, CaseIterable, Codable {
    case fat32, exfat
    static let limit = 11
    var title: String { self == .fat32 ? "FAT32" : "exFAT" }
    var players: String {
        self == .fat32 ? "All Pioneer DJ and AlphaTheta players with USB read it."
            : "Only CDJ-3000, 3000X and 1500X, XDJ-AZ, AN, XZ and RX3, OPUS-QUAD and OMNIS-DUO read it."
    }
    var rule: String { "Up to \(Self.limit) \(self == .fat32 ? "capital letters" : "letters"), digits, spaces, - and _" }
    func clean(_ name: String) -> String {
        let plain = name.filter { $0.isASCII && ($0.isLetter || $0.isNumber || " -_".contains($0)) }
        return String((self == .fat32 ? plain.uppercased() : plain).prefix(Self.limit))
    }
}

struct UsbFormatOrder: Encodable {
    let drive: String
    var identity: String?
    var filesystem: UsbFormat?
    var name: String?
    let keep: [String]
}
struct UsbFormatted: Decodable { let path, name, filesystem: String }
struct UsbFormatStop: Decodable, LocalizedError {
    let error: String
    let canceled, erased: Bool
    var errorDescription: String? { error }
}

@MainActor final class FormatModel: ObservableObject {
    enum Step: Equatable { case reading, choose, confirm, running, failed }
    @Published var step = Step.reading
    @Published var drive: UsbDrive?
    @Published var kind = UsbFormat.fat32 { didSet { name = kind.clean(name) } }
    @Published var name = ""
    @Published var problem = ""
    @Published var checking = false
    @Published var stage = ""
    @Published var stopping = false
    private(set) var erased = false
    private(set) var target: String
    private let keep: [String]
    private var line: ExportLine?

    init(_ target: String, keep: [String]) { self.target = target; self.keep = keep }

    var title: String { name.trimmingCharacters(in: .whitespaces) }
    var canCancel: Bool { !["erasing", "checking"].contains(stage) }

    private func look(_ order: UsbFormatOrder) async throws -> UsbDrive {
        try await Task.detached(priority: .userInitiated) {
            try JSONDecoder().decode(UsbDrive.self, from: ExportTool.run(["--drive"], job: order))
        }.value
    }
    func read() {
        step = .reading; problem = ""
        Task {
            do {
                let found = try await look(UsbFormatOrder(drive: target, keep: keep))
                drive = found
                target = found.node
                if name.isEmpty { name = kind.clean(found.volumes.isEmpty ? "" : found.name).trimmingCharacters(in: .whitespaces) }
                if name.isEmpty { name = "NU CRATE" }
                step = .choose
            } catch { fail(error) }
        }
    }
    func proceed() {
        guard step == .choose, !checking, !title.isEmpty else { return }
        checking = true; problem = ""
        Task {
            do {
                let found = try await look(UsbFormatOrder(drive: target, filesystem: kind, name: title, keep: keep))
                if let wrong = found.nameProblem { problem = wrong + "." } else { drive = found; if found.refused == nil { step = .confirm } }
            } catch { fail(error) }
            checking = false
        }
    }
    func run() async -> UsbFormatted? {
        guard step == .confirm, let drive, drive.refused == nil, let identity = drive.identity else { return nil }
        step = .running; stage = ""; stopping = false; erased = false
        let order = UsbFormatOrder(drive: drive.node, identity: identity, filesystem: kind, name: title, keep: keep)
        let line = ExportLine()
        self.line = line
        defer { self.line = nil }
        struct Stage: Decodable { let stage: String }
        do {
            let last = try await Task.detached(priority: .userInitiated) {
                try await ExportTool.follow(["--format"], order, line) { data in
                    if let next = try? JSONDecoder().decode(Stage.self, from: data) { DispatchQueue.main.async { self.stage = next.stage } }
                }
            }.value
            if let stop = try? JSONDecoder().decode(UsbFormatStop.self, from: last) { throw stop }
            guard let done = try? JSONDecoder().decode(UsbFormatted.self, from: last) else {
                throw UsbFormatStop(error: "The format stopped unexpectedly. Format the USB again before you use it.", canceled: false, erased: true)
            }
            return done
        } catch { fail(error); return nil }
    }
    func cancel() { stopping = true; line?.cancel() }
    private func fail(_ error: Error) {
        erased = (error as? UsbFormatStop)?.erased ?? false
        let text = error.localizedDescription
        problem = text.hasSuffix(".") ? text : text + "."
        step = .failed
    }
}

struct UsbFormatStep: View {
    @ObservedObject var format: FormatModel
    let back: () -> Void
    let erase: () -> Void
    @State private var armed = false
    private func leave() {
        switch format.step {
        case .confirm: format.step = .choose
        case .running: break
        default: back()
        }
    }
    var body: some View {
        Group {
            switch format.step {
            case .reading: ProgressView().controlSize(.small).accessibilityLabel("Reading the USB")
            case .choose:
                if let reason = format.drive?.refused {
                    UsbEnd(symbol: "exclamationmark", title: "This drive cannot be formatted here", text: reason) { Button(action: back) { Text("Back").outline() } }
                } else { choose }
            case .confirm: confirm
            case .running: running
            case .failed:
                UsbEnd(symbol: "exclamationmark", title: "Not formatted", text: format.problem) {
                    Button { format.read() } label: { Text("Try again").outline() }
                    Button(action: back) { Text("Back").outline() }
                }
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { Button("Back", action: leave).keyboardShortcut(.cancelAction).opacity(0).accessibilityHidden(true).disabled(format.step == .running) }
    }

    private var choose: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Format this USB").font(Theme.brand(19)).padding(.bottom, 18)
            HStack(spacing: 12) { ForEach(UsbFormat.allCases, id: \.self, content: card) }
                .fixedSize(horizontal: false, vertical: true).padding(.bottom, 22)
            Text("Name").font(Theme.text(13, .medium)).padding(.bottom, 8)
            HStack(spacing: 14) {
                StudioField(title: "Name", text: $format.name).frame(width: 190)
                    .onChange(of: format.name) {
                        let clean = format.kind.clean(format.name)
                        if clean != format.name { format.name = clean }
                        format.problem = ""
                    }
                Text(format.problem.isEmpty ? format.kind.rule : format.problem).font(Theme.text(12.5))
                    .foregroundStyle(format.problem.isEmpty ? Theme.tertiary : Theme.ink).fixedSize(horizontal: false, vertical: true)
            }.padding(.bottom, 28)
            HStack(spacing: 10) {
                Button(action: back) { Text("Cancel").outline() }
                Button { format.proceed() } label: { Text("Continue").outline(!format.title.isEmpty) }.disabled(format.title.isEmpty || format.checking)
            }
        }.frame(width: 560).padding(.top, 72).frame(maxHeight: .infinity, alignment: .top)
    }
    private func card(_ kind: UsbFormat) -> some View {
        let on = format.kind == kind
        return Button { format.kind = kind } label: {
            VStack(alignment: .leading, spacing: 9) {
                HStack(spacing: 9) {
                    Image(systemName: on ? "checkmark.circle.fill" : "circle").font(.system(size: 15)).foregroundStyle(on ? Theme.ink : Theme.tertiary)
                    Text(kind.title).font(Theme.text(15, .semibold))
                    Spacer(minLength: 0)
                    if kind == .fat32 { Text("Recommended").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary) }
                }
                Text(kind.players).font(Theme.text(13)).foregroundStyle(Theme.secondary).multilineTextAlignment(.leading).lineSpacing(2)
            }.padding(15).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(on ? Theme.ink : Theme.faint, lineWidth: on ? 1.5 : 1))
                .contentShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }.accessibilityLabel(kind.title + (kind == .fat32 ? ", recommended" : "")).accessibilityHint(kind.players)
            .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var confirm: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Erase \(format.drive?.name ?? "this USB")?").font(Theme.brand(19)).lineLimit(1).padding(.bottom, 18)
            Rule()
                .task { armed = false; try? await Task.sleep(for: .milliseconds(700)); armed = !Task.isCancelled }
            row("Drive", format.drive?.about ?? "")
            row("On it now", format.drive?.held ?? "")
            row("After", "Empty   ·   \(format.kind.title)   ·   \(format.title)")
            Text("Everything on the drive is erased. This cannot be undone.").font(Theme.text(13.5, .medium)).padding(.top, 20).padding(.bottom, 24)
            HStack(spacing: 10) {
                Button { format.step = .choose } label: { Text("Cancel").outline(true) }.keyboardShortcut(.defaultAction)
                Button { if armed { erase() } } label: { Text("Erase and format").outline() }
            }
        }.frame(width: 560).padding(.top, 72).frame(maxHeight: .infinity, alignment: .top)
    }
    private func row(_ label: String, _ value: String) -> some View {
        VStack(spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                Text(label).foregroundStyle(Theme.tertiary).frame(width: 110, alignment: .leading)
                Text(value).monospacedDigit().fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }.font(Theme.text(13.5)).padding(.vertical, 11)
            Rule()
        }.accessibilityElement(children: .combine)
    }

    private var running: some View {
        let title = format.stage == "checking" ? "Checking the USB" : format.stage == "erasing" ? "Formatting as \(format.kind.title)" : format.stopping ? "Stopping…" : "Closing the USB"
        return VStack(spacing: 14) {
            ProgressView().controlSize(.small).padding(.bottom, 4)
            Text(title).font(Theme.brand(19))
            Text("Keep the USB connected.").font(Theme.text(13.5)).foregroundStyle(Theme.secondary)
        }.accessibilityElement(children: .combine)
    }
}

struct UsbFormatCancel: View {
    @ObservedObject var format: FormatModel
    var body: some View {
        if format.step == .running, format.canCancel {
            Button { format.cancel() } label: { Text(format.stopping ? "Stopping…" : "Cancel").outline() }.disabled(format.stopping)
        }
    }
}
