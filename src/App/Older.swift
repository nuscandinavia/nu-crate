import SwiftUI

extension View {
    @ViewBuilder func restsInCenter() -> some View {
        if #available(macOS 15, *) { defaultScrollAnchor(.center, for: .alignment) } else { self }
    }
}
