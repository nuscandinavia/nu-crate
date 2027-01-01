import AppKit
import IOKit

@_silgen_name("nu_drive_mark")
private func driveMark(_ path: UnsafePointer<UInt8>?, _ size: Int) -> UInt64

enum UsbEject {
    struct Other: LocalizedError {
        let name: String
        var errorDescription: String? { "“\(name)” was disconnected in between. Eject the connected USB in Finder." }
    }
    static func mark(_ url: URL) -> UInt64 {
        var path = UsbVolume.real(url).path
        return path.withUTF8 { driveMark($0.baseAddress, $0.count) }
    }
    static func run(_ url: URL, _ mark: UInt64, name: String) throws {
        guard mark != 0, self.mark(url) == mark else { throw Other(name: name) }
        try NSWorkspace.shared.unmountAndEjectDevice(at: url)
    }
}
