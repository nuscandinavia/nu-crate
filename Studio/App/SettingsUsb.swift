import SwiftUI
import StudioKit

struct SettingsUsb: View, SettingsPane {
    @ObservedObject var lib: Library
    @ObservedObject private var stick: StickSettings
    @State private var place: StickPlace

    init(lib: Library, place: StickPlace = StickPlace()) {
        (self.lib, stick) = (lib, lib.stick)
        _place = State(initialValue: place)
    }

    var body: some View {
        InstantImportSettings(model: lib.past.instant)
        divider()
        UsbSettingsPage(lib: lib, stick: stick, place: $place).onAppear { stick.look() }
        divider()
        heading("Export")
        check(PlayerSettings.converts, $stick.player.convert)
        note("FLAC, ALAC, AAC → AIFF on USB · source files unchanged")
    }
}

struct UsbSettingsPage: View {
    let lib: Library
    @ObservedObject var stick: StickSettings
    @Binding var place: StickPlace

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StickOrigin(stick: stick).padding(.bottom, 12)
            PlayerScreen(place: place, stick: stick, name: lib.headline, tracks: lib.rows.prefix(8).compactMap { lib.tracks[$0] }, known: lib.catalog.facts).textCase(nil)
            PlayerSettings(stick: stick, place: $place)
        }
    }
}
