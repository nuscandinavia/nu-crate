import Combine
import SwiftUI
public enum StudioCovers {
    @MainActor public static var asyncLookup: ((String,String?) async -> CGImage?)?
    /// Song paths whose cover changed on disk.
    @MainActor public static let changed=PassthroughSubject<Set<String>,Never>()
}
