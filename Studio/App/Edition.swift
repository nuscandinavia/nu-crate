import Foundation

enum Edition {
    static let name = "NU CRATE"
    static let missing = "A part of NU CRATE is missing. Install it again."
    static let bundle = "app.nucrate"

    private static func given(_ key: String) -> URL? {
        ProcessInfo.processInfo.environment[key].flatMap { $0.isEmpty ? nil : URL(fileURLWithPath: $0, isDirectory: true).standardizedFileURL }
    }
    private static let support = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/\(name)", isDirectory: true)
    private static let resources = Bundle.main.resourceURL ?? Bundle.main.bundleURL

    static let parts = given("NU_PARTS") ?? resources.appendingPathComponent("Studio", isDirectory: true)
    static let data = given("NU_DATA") ?? support.appendingPathComponent("Data", isDirectory: true)
    static let backups = given("NU_BACKUPS") ?? support.appendingPathComponent("Backups", isDirectory: true)

    static func place(_ name: String) -> URL {
        if name == "Data" { return data }
        if name.hasPrefix("Data/") { return data.appendingPathComponent(String(name.dropFirst(5))) }
        if name.hasPrefix("../Resources/") { return resources.appendingPathComponent(String(name.dropFirst(13))) }
        return parts.appendingPathComponent(name)
    }

    static func prepare(making: Bool = true) throws {
        if making { for folder in [data, backups] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700]) } }
        for (key, folder) in [("NU_DATA", data), ("NU_PARTS", parts), ("NU_BACKUPS", backups)] { setenv(key, folder.path, 1) }
        UserDefaults.standard.register(defaults: [AnalysisSettings.ask: true, FileTags.key: FileTags.defaultOn])
    }
}

enum LibraryBridge: String {
    case snapshot, tracks, sets, files

    static let interrupted = "NU CRATE could not confirm the change. Refresh the library and check Rekordbox before trying again."

    static func failure(_ events: [(name: String, stage: String?)], _ reason: String? = nil) -> String {
        let why = reason.map { $0.hasSuffix(".") ? $0 : $0 + "." }
        if events.contains(where: { $0.name == "restored" }) { return "\(why ?? "The change failed.") The backup was put back." }
        return events.contains { $0.stage == "write" } ? interrupted : "\(why ?? "This could not finish.") Rekordbox is unchanged."
    }

    var tool: URL { studioHelper("Rekordbox/target/release/studio_library") }
    var words: [String] { [rawValue] }
}
