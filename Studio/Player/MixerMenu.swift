import SwiftUI

struct MixerMenu: View {
    @AppStorage("studio.headroom") private var headroom = 6
    @AppStorage(MasterLimiter.key) private var limiter = MasterLimiter.standard
    @AppStorage(Loudness.key) private var auto = false
    @AppStorage(LoadLock.key) private var locked = LoadLock.usual

    var body: some View {
        Picker("Headroom", selection: $headroom) {
            Text("6 dB").tag(6)
            Text("None").tag(0)
        }.pickerStyle(.inline)
        Divider()
        Toggle("Limiter", isOn: $limiter)
        Toggle("Auto gain", isOn: $auto)
        Divider()
        Toggle("Load lock on playing decks", isOn: $locked)
    }
}
