import SwiftUI
import StudioKit

struct SheetQuit:NSViewRepresentable {
    final class Mark:NSView {
        var blocks=true {didSet {apply()}}
        func apply() {window?.preventsApplicationTerminationWhenModal=blocks}
        override func viewDidMoveToWindow() {super.viewDidMoveToWindow();apply()}
        override func hitTest(_ point:NSPoint)->NSView? {nil}
    }
    let blocks:Bool
    func makeNSView(context:Context)->Mark {let mark=Mark();mark.blocks=blocks;return mark}
    func updateNSView(_ mark:Mark,context:Context) {mark.blocks=blocks}
}
struct StudioSheet:View {
    @ObservedObject var lib:Library
    @EnvironmentObject var timing:StudioTiming
    @State private var childHandlesEscape=false
    let panel:Panel
    @State var query=""
    private func close() { if lib.panel == panel { lib.panel=nil } }
    private var held:Bool { lib.exportBusy && [.manager,.export].contains(panel) }
    private var title:String {
        switch panel {
        case .create:PlaylistDraft.title
        case .smart:SmartSheet.title
        case .manager,.export:"USB export"
        default:panel.rawValue
        }
    }
    private var titleBar:some View {
        HStack {
            Text(title).font(Theme.brand(20))
            Spacer()
            if panel == .keyboard { StudioField(title:"Search",text:$query).frame(width:210) }
            if panel == .tags {TagSteps()}
            SmallButton("xmark","Close"){close()}
                .keyboardShortcut(childHandlesEscape ? nil : .cancelAction)
                .disabled(held)
        }.frame(height:58).padding(.horizontal,22)
    }
    var body:some View {
        VStack(spacing:0){
            if panel != .remove,panel != .added,panel != .settings {
                titleBar
                Rule()
            }
            switch panel {
            case .remove: RemovePanel(lib:lib)
            case .added: AddedPanel(lib:lib)
            case .settings: SettingsView(lib:lib, titleBar:AnyView(titleBar))
            case .manager: PlaylistManager(lib:lib)
                .frame(width:min(1040,(NSScreen.main?.visibleFrame.width ?? 1150)-80),
                       height:min(640,(NSScreen.main?.visibleFrame.height ?? 850)-165))
                .interactiveDismissDisabled(lib.exportBusy)
            case .keyboard:
                ScrollView {
                    VStack(alignment:.leading,spacing:0) {
                        ShortcutPicker().padding(.bottom,16)
                        ShortcutGuide().padding(.bottom,16)
                        ShortcutTables(filter:query)
                    }.padding(.horizontal,28).padding(.vertical,20)
                }.frame(width:704,height:min(600,(NSScreen.main?.visibleFrame.height ?? 850)-170))
            case .export: ExportPanel(lib:lib)
            case .create: PlaylistName(lib:lib)
            case .smart: SmartEditor(lib:lib)
            case .tags: TagEditor(lib:lib)
            case .info:
                if let s=lib.tracks[lib.selected ?? ""] {
                    VStack(alignment:.leading,spacing:10){Text(s.title).font(Theme.brand(17));Text(s.artist);Text(s.album);Text("\(s.genre)   \(s.tempo.formatted()) BPM   \(s.key)   \(s.released)");Text(s.path).foregroundStyle(Theme.tertiary)}.textSelection(.enabled).frame(width:440,alignment:.leading).padding(24)
                } else {Text("No track selected").padding()}
            case .edits:
                ChangesPanel(lib:lib,timing:timing)
            }
        }
        .background(.black).foregroundStyle(.white).preferredColorScheme(.dark).buttonStyle(.plain).font(.system(size:13.5)).tint(.white)
        .background(SheetQuit(blocks:held || [.create,.smart,.tags].contains(panel)))
        .interactiveDismissDisabled(held || childHandlesEscape)
        .onPreferenceChange(CrateHandlesEscapeKey.self) { childHandlesEscape=$0 }
        .studioEscape {
            if childHandlesEscape { return false }
            if !held { close() }
            return true
        }
    }
}
