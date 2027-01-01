import AppKit
import Combine
import StudioKit

@_silgen_name("nu_studio_stick")
private func stickAnswer(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

@MainActor final class StickSettings: ObservableObject {
    struct Choice: Decodable, Hashable { let id, name: String }
    struct Field: Decodable, Identifiable {
        let id, group, name: String
        let choices: [Choice]
        var toggles: Bool { choices.map(\.id) == ["off", "on"] }
    }
    struct Menus: Decodable, Equatable { let cats, sorts: [String], column: String, colors: [String] }
    struct Source: Decodable, Equatable {
        var stamp = "", files = [String: String]()
        var profile: String?
        var menus: Menus?
    }
    struct Settled: Decodable, Equatable {
        var screen = false, player = false
        var values = [String: String?](), base = [String: String?](), files = [String: String]()
    }
    private struct Look: Encodable { let `do` = "look"; let folder, menus: String?, stamp: String }
    private struct Settle: Encodable {
        let `do` = "settle"
        let rekordbox: [String: String], saved, own: [String: String]
        let screen, player: Bool?
    }

    static let rekordbox = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Pioneer/rekordbox6")
    static let fields: [Field] = ask(["do": "fields"]) ?? []
    static let colors = ["Default"] + TrackPalette.plain.dropFirst()

    let folder: URL?
    private let library: URL
    var saves: Bool
    @Published private(set) var source = Source()
    @Published private(set) var settled = Settled()
    @Published private var order: OwnMenus { didSet { if saves { order.save() } } }
    @Published var player: PlayerSetup { didSet { if player != oldValue { settle(); if saves { player.save() } } } }
    @Published private(set) var problem = ""

    init(library: URL, folder: URL?, saves: Bool) {
        (self.library, self.folder, self.saves) = (library, folder, saves)
        order = OwnMenus.stored()
        player = PlayerSetup.stored()
        settle()
    }

    private static func ask<Answer: Decodable>(_ question: some Encodable) -> Answer? {
        guard let bytes = try? JSONEncoder().encode(question) else { return nil }
        let found = bytes.withUnsafeBytes { raw in kernelAnswer { stickAnswer(raw.bindMemory(to: UInt8.self).baseAddress, raw.count, $0) } }
        return found.flatMap { try? JSONDecoder().decode(Answer.self, from: $0) }
    }

    func look() {
        if !problem.isEmpty { problem = "" }
        guard let next: Source = Self.ask(Look(folder: folder?.path, menus: library.path, stamp: source.stamp)), next != source else { return }
        source = next
        TrackPalette.name(source.menus?.colors ?? [])
        settle()
    }
    private func settle() {
        let next: Settled? = Self.ask(Settle(rekordbox: source.files, saved: player.saved?.files ?? [:], own: player.own, screen: player.screen, player: player.sends))
        if let next, next != settled { settled = next }
    }

    var usual: DeviceMenus { source.menus.map { DeviceMenus(cats: $0.cats, sorts: $0.sorts, column: $0.column) } ?? DeviceMenus() }
    var menus: DeviceMenus {
        get { DeviceMenus(cats: order.cats ?? usual.cats, sorts: order.sorts ?? usual.sorts, column: order.column ?? usual.column) }
        set {
            let now = menus, base = usual
            if newValue.cats != now.cats { order.cats = newValue.cats == base.cats ? nil : newValue.cats }
            if newValue.sorts != now.sorts { order.sorts = newValue.sorts == base.sorts ? nil : newValue.sorts }
            if newValue.column != now.column { order.column = newValue.column == base.column ? nil : newValue.column }
        }
    }

    var found: Bool { !source.files.isEmpty || source.menus != nil }
    var changed: Bool { order != OwnMenus() || player != PlayerSetup(convert: player.convert) }
    var origin: String { changed ? "Changed here" : found ? "From Rekordbox" : "No Rekordbox settings on this Mac" }
    struct Own: Equatable {
        let order: OwnMenus, player: PlayerSetup
        init(_ order: OwnMenus, _ player: PlayerSetup) { (self.order, self.player) = (order, player) }
        init(_ convert: Bool) { self.init(OwnMenus(), PlayerSetup(convert: convert)) }
    }
    var choices: Own {
        var player = player
        player.convert = false
        return Own(order, player)
    }
    var own: Own {
        get { Own(order, player) }
        set { (order, player) = (newValue.order, newValue.player) }
    }
    func restore(_ data: Data?, _ key: String) {
        if key == DeviceMenus.key { order = data.flatMap { try? JSONDecoder().decode(OwnMenus.self, from: $0) }?.valid ?? OwnMenus() }
        else { player = data.flatMap { try? JSONDecoder().decode(PlayerSetup.self, from: $0) } ?? PlayerSetup() }
    }

    func value(_ field: String) -> String? { settled.values[field] ?? nil }
    func title(_ field: String) -> String {
        let now = value(field)
        return Self.fields.first { $0.id == field }?.choices.first { $0.id == now }?.name ?? (player.saved == nil ? "As in Rekordbox" : "As on the USB")
    }
    func set(_ field: String, _ value: String) {
        player.own[field] = value == settled.base[field] ?? nil ? nil : value
    }
    var screen: Bool {
        get { settled.screen }
        set { player.screen = newValue == !source.files.isEmpty ? nil : newValue }
    }
    var sends: Bool {
        get { settled.player }
        set { player.sends = newValue == (!source.files.isEmpty || player.saved != nil) ? nil : newValue }
    }
    private var usualNames: [String] {
        let found = source.menus?.colors ?? []
        return found.isEmpty ? Array(Self.colors.dropFirst()) : found
    }
    var names: [String] {
        get { player.names ?? usualNames }
        set { player.names = newValue == usualNames ? nil : newValue }
    }
    var display: PlayerSetup.Display? {
        guard screen else { return nil }
        let plain = PlayerSetup.Display()
        return .init(waveform: value("waveform") ?? plain.waveform, playhead: value("playhead") ?? plain.playhead, key: value("key") ?? plain.key, overview: value("overview") ?? plain.overview)
    }
    var profile: String? { sends ? source.profile : nil }

    func copy() {
        let panel = NSOpenPanel()
        panel.title = "USB with saved My Settings"
        panel.canChooseDirectories = true; panel.canChooseFiles = false
        guard panel.runModal() == .OK, let url = panel.url.map(UsbVolume.real) else { return }
        Task { await copy(from: url) }
    }
    func copy(from url: URL) async {
        struct Copied: Decodable { let name: String; let files: [String: String] }
        do {
            let copied = try await Task.detached { try JSONDecoder().decode(Copied.self, from: ExportTool.run(["--settings", url.path])) }.value
            player.saved = .init(name: copied.name, date: Date(), files: copied.files)
            player.sends = nil
            problem = ""
        } catch { problem = error.localizedDescription }
    }
}
