import Foundation

@_silgen_name("nu_rekordbox_home")
private func homeAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct RekordboxHome: Decodable, Equatable {
    enum State: String, Decodable { case here, away, lost, old, none }
    let state: State, path, drive: String
    var folder: URL { URL(fileURLWithPath: path, isDirectory: true) }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var known: RekordboxHome?
    static var now: RekordboxHome { lock.withLock { known } ?? look() }

    static var there: Bool { [.here, .away, .lost].contains(now.state) }

    @discardableResult static func look(_ home: URL = FileManager.default.homeDirectoryForCurrentUser) -> RekordboxHome {
        let usual = RekordboxHome(state: .none, path: home.appendingPathComponent("Library/Pioneer/rekordbox").path, drive: "")
        let input = try? JSONSerialization.data(withJSONObject: ["home": home.path])
        let found = input.flatMap { input in input.withUnsafeBytes { bytes in kernelAnswer { homeAsk(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } } }
        let next = found.flatMap { try? JSONDecoder().decode(Self.self, from: $0) } ?? usual
        lock.withLock { known = next }
        return next
    }
}
