import SwiftUI
import StudioKit
import ImageIO
import AppKit

struct Rule:View {
    var vertical=false
    var body:some View { Rectangle().fill(StudioInk.rule).frame(width:vertical ? 1:nil,height:vertical ? nil:1) }
}
extension View {
    func studioFieldBorder(_ focused:Bool) -> some View {
        overlay(Capsule(style:.circular).strokeBorder(focused ? StudioInk.second : StudioInk.edge).allowsHitTesting(false))
    }
    func outline(_ active:Bool=false,lit:Bool=false)->some View { modifier(StudioOutline(active:active,lit:lit)) }
    func studioPrompt(_ text:String,shown:Bool)->some View {
        background(alignment:.leading){if shown {Text(text).foregroundStyle(Theme.tertiary).lineLimit(1).allowsHitTesting(false).accessibilityHidden(true)}}
    }
}
struct StudioOutline:ViewModifier {
    let active,lit:Bool
    @State private var hover=false
    @Environment(\.isEnabled) private var enabled
    func body(content:Content)->some View {
        let shape=Capsule(style:.circular),over=hover && enabled
        content.padding(.horizontal,14).frame(height:34).foregroundStyle(active ? Color.black:lit || over ? Theme.ink:Theme.secondary)
            .background(shape.fill(active ? Theme.ink.opacity(over ? 0.88:1):over ? StudioInk.hover:.clear))
            .overlay(shape.strokeBorder(active ? .clear:lit ? Theme.ink:StudioInk.edge,lineWidth:lit ? 1.5:1))
            .contentShape([.interaction,.focusEffect],shape).onHover{hover=$0}
    }
}
struct StudioField:View {
    let title:String
    @Binding var text:String
    @FocusState private var focused:Bool
    var body:some View {
        TextField(title,text:$text,prompt:Text(verbatim:""))
            .textFieldStyle(.plain).focused($focused).defaultFocus($focused,false)
            .studioPrompt(title,shown:text.isEmpty && !focused)
            .padding(.horizontal,13).frame(height:34)
            .studioFieldBorder(focused)
            .onExitCommand { focused=false }
    }
}
struct SmallButton:View {
    let symbol:String
    let label:String
    let on:Bool?
    let action:()->Void
    @State private var hover=false
    @Environment(\.isEnabled) private var enabled
    private let shape=RoundedRectangle(cornerRadius:7,style:.continuous)
    var body:some View {
        Button(action:action){Image(systemName:symbol).font(.system(size:15,weight:.medium)).frame(width:34,height:34)
            .foregroundStyle(on==true || hover && enabled ? Theme.ink:on==nil ? Theme.secondary:Theme.tertiary)
            .background(shape.fill(hover && enabled ? StudioInk.hover:.clear)).contentShape(Rectangle()).contentShape(.focusEffect,shape)}
            .onHover{hover=$0}.accessibilityLabel(label).help(label)
    }
    init(_ symbol:String,_ label:String,on:Bool?=nil,action:@escaping ()->Void) {self.symbol=symbol;self.label=label;self.on=on;self.action=action}
}
struct StudioSegments<Value:Hashable>:View {
    let label:String
    let values:[Value]
    @Binding var value:Value
    var fill=false
    var height:CGFloat=30
    var hoverFill:Color = .clear
    let title:(Value)->String
    var hint:(Value)->String={_ in ""}
    var spoken:((Value)->String)?=nil
    @State private var hover:Value?
    var body:some View {
        HStack(spacing:0){
            ForEach(values,id:\.self){item in
                Button{value=item}label:{
                    Worded(title(item)).font(.system(size:12.5,weight:.medium)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.85)
                        .padding(.horizontal,fill ? 2:height>30 ? 14:12).frame(maxWidth:fill ? .infinity:nil).frame(height:height)
                        .foregroundStyle(item==value ? Color.black:hover==item ? Theme.ink:Theme.secondary)
                        .background(Capsule(style:.circular).fill(item==value ? Theme.ink:hover==item ? hoverFill:.clear)).contentShape([.interaction,.focusEffect],Capsule(style:.circular))
                }.onHover{hover=$0 ? item:hover==item ? nil:hover}.help(hint(item)).accessibilityLabel(label+" "+(spoken ?? title)(item)).accessibilityAddTraits(item==value ? .isSelected:[])
            }
        }.overlay(Capsule(style:.circular).strokeBorder(StudioInk.edge).allowsHitTesting(false))
    }
}
struct StudioChoice<Value:Hashable>:View {
    let label:String
    let values:[Value]
    @Binding var value:Value
    var widest:CGFloat?
    let title:(Value)->String
    @State private var hover=false
    @Environment(\.textCase) private var form
    private func shown(_ item:Value)->String {form == .uppercase ? title(item).capitals:title(item)}
    private var limit:CGFloat? {
        guard let widest else {return nil}
        let wide=(shown(value) as NSString).size(withAttributes:[.font:NSFont.monospacedDigitSystemFont(ofSize:12.5,weight:.medium)]).width
        return min(widest,wide.rounded(.up)+1)
    }
    var body:some View {
        Menu {
            ForEach(values,id:\.self){item in
                Button{value=item}label:{if item==value {Label(shown(item),systemImage:"checkmark")} else {Text(shown(item))}}
            }
        }label:{
            HStack(spacing:6) {
                Text(shown(value)).textCase(nil).font(.system(size:12.5,weight:.medium)).monospacedDigit().lineLimit(1).truncationMode(.middle).frame(width:limit)
                Image(systemName:"chevron.down").font(.system(size:10,weight:.medium)).foregroundStyle(Theme.secondary)
            }.foregroundStyle(Theme.ink).padding(.horizontal,12).frame(height:30).contentShape([.interaction,.focusEffect],Capsule(style:.circular))
            .background(Capsule(style:.circular).fill(hover ? StudioInk.hover:.clear)).overlay(Capsule(style:.circular).strokeBorder(StudioInk.edge))
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().onHover{hover=$0}
        .accessibilityLabel(label).accessibilityValue(title(value))
    }
}
struct StudioHome:View {
    @ObservedObject var lib:Library
    @StateObject private var timing=StudioTiming()
    @FocusState private var searching:Bool
    @State private var childHandlesEscape=false
    @State private var monitor:Any?
    @State private var keymap=SplitKeys()
    @ObservedObject private var keyboard=KeyboardPlans.shared
    @AppStorage("studio.keyHighlights") private var keyHighlights=true
    @AppStorage(WaveShape.key) private var shape=WaveShape.standard
    @ObservedObject private var layout=SoundLayout.shared
    @ObservedObject private var room=DeckRoom.shared
    @ObservedObject private var lesson=NoteLesson.shared
    @AppStorage(CueKernel.notation) private var camelot=true
    var body:some View {
        VStack(spacing:0) {
            header
            Rule()
            if lib.showDecks {
                DeckPanel(decks:lib.visible,active:$lib.active,onTrackDrop:{id,n in
                    guard lib.panel==nil,lib.load(id,to:n) else{return false}
                    if lib.rows.contains(id){lib.selected=id}
                    lib.filterFocus=false
                    return true
                },onEject:{if lib.panel==nil {lib.eject($0)}}).environment(\.trackMenu,lib)
                Rule()
            }
            StudioSplit(open:(lib.inspector || lesson.on)) {
                Sidebar(lib:lib)
            } center:{
                VStack(spacing:0) {
                    listBar
                    Rule()
                    if FirstWindow.shows(lib) {FirstWindow(lib:lib)}
                    else if lib.folder==PlayHistory.folder {HistoryPage(lib:lib,past:lib.past,query:lib.query)}
                    else if lib.folder==Upkeep.folder {UpkeepPage(lib:lib,upkeep:lib.upkeep)}
                    else {
                        if let set=lib.past.set(lib.folder),!set.tapes.isEmpty {SetTapes(lib:lib,set:set,player:lib.past.tape)}
                        if lib.folder==CompareLists.folder {CompareStrip(lib:lib,compare:lib.compare)}
                        PlayingOrderStrip(lib:lib,model:lib.playingOrder,shown:lib.rows.count)
                        FilterBar(lib:lib,quick:lib.quick)
                        BrowserTable(lib:lib)
                    }
                }
            } trailing:{ SidePanel(lib:lib) }.modifier(NoteTeaching(lib:lib))
        }
        .foregroundStyle(.white).background(Color.black).preferredColorScheme(.dark)
        .tint(.white).font(.system(size:13.5)).buttonStyle(.plain)
        .frame(minWidth:1120,minHeight:room.least(lib.showDecks ? DeckSizes(lib.visible.count,shape):nil))
        .sheet(item:$lib.panel){ panel in StudioSheet(lib:lib,panel:panel).environmentObject(timing) }
        .onPreferenceChange(CrateHandlesEscapeKey.self) { childHandlesEscape=$0 }
        .studioEscape {
            if IntroGate.shared.back() || lesson.back() { return true }
            if !lib.message.isEmpty { lib.message="" }
            else if childHandlesEscape { return false }
            else if AutoOffer.shared.leave() || SongPreview.shared.stop() { return true }
            else { _=lib.retreat() }
            return true
        }
        .onChange(of:lib.history.count,initial:true){ timing.refresh(lib) }
        .onChange(of:lib.panel) { if lib.panel != nil { NSApp.mainWindow?.makeFirstResponder(nil) } }
        .onChange(of:lib.filterFocus) { searching=lib.filterFocus }
        .onChange(of:searching){lib.filterFocus=searching}
        .onChange(of:lib.query){lib.applyQuery()}
        .onReceive(SoundNotes.said){lib.message=$0}
        .modifier(UsbWatch(lib:lib))
        .modifier(TagDeletion(lib:lib,all:lib.mytags))
        .onAppear{
            if lib.previews || monitor != nil {return}
            monitor=NSEvent.addLocalMonitorForEvents(matching:[.keyDown,.keyUp,.flagsChanged]){ e in
                MainActor.assumeIsolated{keymap.handle(e,lib)} ? nil:e
            }
        }
        .onDisappear{if let m=monitor{NSEvent.removeMonitor(m);monitor=nil}}
        .overlay(alignment:.bottom){if !lib.message.isEmpty {
            Button{lib.message=""}label:{
                HStack(spacing:9){Text(lib.message);Image(systemName:"xmark").font(.system(size:11,weight:.semibold)).foregroundStyle(Theme.secondary)}
                    .font(.system(size:13,weight:.medium)).foregroundStyle(Theme.ink).padding(.leading,16).padding(.trailing,13).padding(.vertical,9).frame(minHeight:36)
                    .background(RoundedRectangle(cornerRadius:18,style:.circular).fill(.black)).overlay(RoundedRectangle(cornerRadius:18,style:.circular).strokeBorder(Theme.tertiary))
                    .contentShape([.interaction,.focusEffect],RoundedRectangle(cornerRadius:18,style:.circular))
            }.buttonStyle(.plain).accessibilityLabel(lib.message).accessibilityHint("Dismiss").padding()
        }}
        .modifier(AutoOfferOver(lib:lib))
        .modifier(IntroOver(lib:lib))
    }
    var header:some View {
        HStack(spacing:12) {
            AboutMark().padding(.trailing,2.5)
            Rule(vertical:true).frame(height:19).padding(.horizontal,5)
            StudioSegments(label:"Show",values:[2,4],value:Binding(get:{lib.showDecks ? lib.count:0},set:{
                lib.setCount($0);lib.showDecks=true
            }),height:34){"\($0) decks"}.fixedSize()
            WaveformSegments().disabled(!lib.showDecks)
            SmallButton("rectangle.split.1x2",lib.showDecks ? "Hide decks":"Show decks",on:lib.showDecks){lib.showDecks.toggle()}
            Spacer(minLength:0).layoutPriority(-1)
            RecordingStatus().layoutPriority(2)
            if let files=lib.files {FileTagsStatus(lib:lib,tags:files).layoutPriority(1)}
            InstantImportStatus(model:lib.past.instant).layoutPriority(1)
            ArrivalsStatus().layoutPriority(1)
            AnalysisStatus(lib:lib).layoutPriority(1)
            MasterBar(decks:lib.count).layoutPriority(2)
            SmallButton("gearshape","Settings  ⌘,"){lib.settings()}
            Rule(vertical:true).frame(height:20)
            Button { lib.panel = .manager } label: {
                UsbMark(height:18).foregroundStyle(.black).frame(width:34,height:34).background(Circle().fill(Theme.ink)).contentShape([.interaction,.focusEffect],Circle())
            }.help("USB export").accessibilityLabel("USB export")
        }.padding(.leading,88).padding(.trailing,18).frame(height:60)
            .background(StudioWindowDrag())
    }
    var listBar:some View {
        HStack(spacing:12){
            if let set=lib.past.set(lib.folder) {HistoryHeading(lib:lib,set:set)}
            else {Text(lib.headline).font(Theme.brand(18)).lineLimit(1)}
            if !lib.paged {FilterCount(lib).layoutPriority(-1)}
            if lib.folder==TagStore.folder {
                Menu{TagListActions(lib:lib)}label:{
                    Image(systemName:"ellipsis").font(.system(size:15,weight:.medium)).foregroundStyle(Theme.tertiary).frame(width:34,height:34).contentShape(Rectangle())
                }.menuStyle(.button).menuIndicator(.hidden).fixedSize().help("Tag List actions").accessibilityLabel("Tag List actions")
            }
            if lib.folder==Upkeep.folder {UpkeepHeading(upkeep:lib.upkeep)} else {Spacer(minLength:0).layoutPriority(-4)}
            if !lib.paged {
                Button{keyHighlights.toggle()}label:{
                    HStack(spacing:7){
                        Text("Master").foregroundStyle(Theme.secondary)
                        Text(lib.masterKey.isEmpty ? "–":CueKernel.label(lib.masterKey,camelot:camelot)).fontWeight(.semibold).monospacedDigit()
                    }.font(.system(size:13,weight:.medium)).fixedSize().outline(lit:keyHighlights && !lib.masterKey.isEmpty)
                }.accessibilityLabel("Highlight keys that match the master").accessibilityValue((keyHighlights ? "On":"Off")+(lib.masterKey.isEmpty ? "":", "+CueKernel.label(lib.masterKey,camelot:camelot))).accessibilityAddTraits(keyHighlights ? .isSelected:[]).help(lib.masterKey.isEmpty ? "No key on the master deck":"Highlight harmonically compatible keys")
                FilterButton(lib:lib,quick:lib.quick).layoutPriority(-2)
            }
            if lib.folder != Upkeep.folder {
                HStack(spacing:8){
                    Image(systemName:"magnifyingglass").foregroundStyle(Theme.tertiary)
                    TextField("Search",text:$lib.query,prompt:Text(verbatim:"")).textFieldStyle(.plain).focused($searching).defaultFocus($searching,false)
                        .studioPrompt("Search",shown:lib.query.isEmpty && !searching)
                        .onExitCommand { searching=false }
                        .onSubmit {if lib.quick.enter() {lib.quick.open=true;searching = !lib.query.isEmpty}}
                    if !lib.query.isEmpty { Button{lib.query=""}label:{Image(systemName:"xmark.circle.fill").foregroundStyle(Theme.secondary)}.accessibilityLabel("Clear search") }
                }.padding(.horizontal,12).frame(minWidth:95,idealWidth:lib.inspector ? 155:210,maxWidth:lib.inspector ? 155:230,minHeight:34,maxHeight:34).studioFieldBorder(searching).layoutPriority(-3)
            }
            SmallButton("sidebar.right",(lib.inspector ? "Hide sidebar":"Show sidebar")+keyboard.hint("inspector"),on:lib.inspector){lib.inspector.toggle()}
        }.frame(height:54).padding(.horizontal,19)
    }
}

struct StudioSplit<Leading:View,Center:View,Trailing:View>:View {
    enum Side {
        case leading,trailing
        var range:ClosedRange<Double> {self == .leading ? 168...360:280...480}
        var normal:Double {self == .leading ? 212:304}
    }
    let open:Bool
    @ViewBuilder let leading:Leading
    @ViewBuilder let center:Center
    @ViewBuilder let trailing:Trailing
    @AppStorage("studio.sidebarWidth") private var sidebar=Side.leading.normal
    @AppStorage("studio.inspectorWidth") private var inspector=Side.trailing.normal
    @State private var drag:(side:Side,width:Double)?
    private let list=520.0
    private func wanted(_ side:Side)->Double {
        let value=drag?.side==side ? drag!.width:side == .leading ? sidebar:inspector
        return min(side.range.upperBound,max(side.range.lowerBound,value.isFinite ? value:side.normal))
    }
    private func widths(_ total:Double)->(leading:Double,trailing:Double) {
        guard open else{return (min(wanted(.leading),max(Side.leading.range.lowerBound,total-list)),0)}
        var left=wanted(.leading),right=wanted(.trailing)
        let over=max(0,left+right+list-total)
        if drag?.side == .leading {left=max(Side.leading.range.lowerBound,left-over)}
        else {right=max(Side.trailing.range.lowerBound,right-over);left=min(left,max(Side.leading.range.lowerBound,total-list-right))}
        return (left.rounded(),right.rounded())
    }
    var body:some View {
        GeometryReader {area in
            let size=widths(area.size.width)
            HStack(spacing:0) {
                leading.frame(width:size.leading)
                divider(.leading,size.leading,area.size.width)
                center.frame(maxWidth:.infinity)
                if open {
                    divider(.trailing,size.trailing,area.size.width)
                    trailing.frame(width:size.trailing)
                }
            }
        }
    }
    private func divider(_ side:Side,_ width:Double,_ total:Double)->some View {
        Rectangle().fill(drag?.side==side ? Theme.secondary:StudioInk.rule).frame(width:1).overlay {
            StudioDivider(label:side == .leading ? "Resize playlists":"Resize sidebar",width:width,trailing:side == .trailing) {drag=(side,$0)} end:{
                let size=widths(total)
                if side == .leading {sidebar=size.leading} else {inspector=size.trailing}
                drag=nil
            } reset:{
                drag=nil
                if side == .leading {sidebar=side.normal} else {inspector=side.normal}
            }.frame(width:9)
        }.zIndex(1)
    }
}
struct StudioDivider:NSViewRepresentable {
    let label:String
    let width:Double
    let trailing:Bool
    let move:(Double)->Void
    let end:()->Void
    let reset:()->Void
    final class Handle:NSView {
        var model:StudioDivider?
        private var start:(x:CGFloat,width:Double)?
        private var moved=false
        override func acceptsFirstMouse(for event:NSEvent?)->Bool {true}
        override func resetCursorRects() {addCursorRect(bounds,cursor:.resizeLeftRight)}
        override func mouseDown(with event:NSEvent) {
            guard let model else{return}
            if event.clickCount==2 {start=nil;model.reset();return}
            start=(event.locationInWindow.x,model.width)
            moved=false
        }
        override func mouseDragged(with event:NSEvent) {
            guard let model,let start else{return}
            NSCursor.resizeLeftRight.set()
            let distance=Double(event.locationInWindow.x-start.x)
            moved=true
            model.move(start.width+(model.trailing ? -distance:distance))
        }
        override func mouseUp(with event:NSEvent) {
            if start != nil,moved {model?.end()}
            start=nil
        }
        private func step(_ distance:Double)->Bool {
            guard let model else{return false}
            model.move(model.width+distance)
            DispatchQueue.main.async {[weak self] in self?.model?.end()}
            return true
        }
        override func isAccessibilityElement()->Bool {true}
        override func accessibilityRole()->NSAccessibility.Role? {.splitter}
        override func accessibilityPerformIncrement()->Bool {step(16)}
        override func accessibilityPerformDecrement()->Bool {step(-16)}
    }
    func makeNSView(context:Context)->Handle {Handle()}
    func updateNSView(_ view:Handle,context:Context) {
        view.model=self
        view.setAccessibilityLabel(label)
        view.setAccessibilityValue(width)
        view.window?.invalidateCursorRects(for:view)
    }
}
struct StudioWindowDrag:NSViewRepresentable {
    class Region:NSView {
        override func mouseDown(with event:NSEvent){
            if event.clickCount==2 {window?.performZoom(nil)} else {window?.performDrag(with:event)}
        }
    }
    func makeNSView(context:Context)->Region { Region() }
    func updateNSView(_ view:Region,context:Context){}
}
struct SidebarRow:ButtonStyle {
    let chosen:Bool
    func makeBody(configuration:Configuration)->some View { Face(chosen:chosen,label:configuration.label) }
    private struct Face:View {
        let chosen:Bool
        let label:ButtonStyleConfiguration.Label
        @State private var hover=false
        var body:some View {
            let shape=RoundedRectangle(cornerRadius:7,style:.continuous)
            label.background(shape.fill(chosen ? .white.opacity(0.10):hover ? Theme.hover:.clear))
                .overlay(shape.strokeBorder(.white.opacity(chosen ? 0.28:0))).contentShape(Rectangle()).contentShape(.focusEffect,shape)
                .onHover{hover=$0}
        }
    }
}
struct Sidebar:View {
    @ObservedObject var lib:Library
    private static let make="New playlist"
    @ViewBuilder func entry(_ name:String,_ id:String,_ icon:String,_ depth:Int=0,folder:Bool=false,count:Int?=nil,@ViewBuilder mark:()->some View={EmptyView()})->some View {
        let chosen=lib.folder==id || id==PlayHistory.folder && lib.past.owns(lib.folder)
        Button {
            if folder { if !lib.opened.insert(id).inserted {lib.opened.remove(id)} }
            else {lib.choose(id)}
        }label:{
            HStack(spacing:10){
                Image(systemName:icon).frame(width:16).foregroundStyle(chosen ? .white:Theme.secondary)
                HStack(alignment:.firstTextBaseline,spacing:5) {
                    ViewThatFits(in:.horizontal) {
                        Text(name).fixedSize(horizontal:true,vertical:false)
                        Text(name).help(name)
                    }.font(.system(size:13.5,weight:chosen ? .semibold:.regular))
                    if let count,count>0 {Text("(\(count.formatted()))").font(.system(size:13).monospacedDigit()).foregroundStyle(Theme.tertiary)}
                }.lineLimit(1)
                Spacer(minLength:1)
                mark()
                if let state=lib.smart.states[id] {SmartMark(state:state)}
                if folder {Image(systemName:lib.opened.contains(id) ? "chevron.down":"chevron.right").font(.system(size:10)).foregroundStyle(Theme.tertiary)}
            }.padding(.leading,Self.inset(depth)).padding(.trailing,12).frame(height:32)
        }.buttonStyle(SidebarRow(chosen:chosen)).modifier(BrowserPlaylistDrop(lib:lib,shelf:id))
    }
    struct Branch:Identifiable {
        let list:Shelf, depth:Int, rule:Bool
        var id:String {list.id}
    }
    @MainActor private final class Branches:ObservableObject {
        private var source=[Shelf]()
        private var opened=Set<String>()
        private var rows=[Branch]()
        func showing(_ lists:[Shelf],_ expanded:Set<String>)->[Branch] {
            if lists != source || expanded != opened {
                source=lists
                opened=expanded
                rows=Sidebar.tree(lists,expanded)
            }
            return rows
        }
    }
    @StateObject private var branches=Branches()
    static func inset(_ depth:Int)->CGFloat { 12+CGFloat(min(depth,2))*14+CGFloat(max(0,depth-2))*6 }
    static func tree(_ lists:[Shelf],_ opened:Set<String>)->[Branch] {
        let under=Dictionary(grouping:lists.lazy.filter{$0.id != "200001"},by:\.parent)
        var rows=[Branch]()
        func add(_ parent:String,_ depth:Int) {
            for list in under[parent] ?? [] {
                let empty=list.kind==0 ? list.ids.isEmpty:list.kind==1 && under[list.id]==nil
                rows.append(Branch(list:list,depth:depth,rule:list.blank && empty))
                if opened.contains(list.id) && depth<10 {add(list.id,depth+1)}
            }
        }
        add("root",0)
        return rows
    }
    var body:some View {
        ScrollView {
            VStack(alignment:.leading,spacing:2){
                entry("All tracks","all","music.note",count:lib.tracks.count)
                entry(TagStore.name,TagStore.folder,"tag",count:lib.tagList.count)
                entry(PlayHistory.name,PlayHistory.folder,"clock.arrow.circlepath")
                if !lib.played.isEmpty || lib.folder=="session"{entry("Session","session","clock")}
                if lib.folder==Upkeep.folder {entry(Upkeep.name,Upkeep.folder,"checklist")}
                Rule().padding(.vertical,6)
                HStack{Text("Playlists").font(.system(size:12.5,weight:.medium)).foregroundStyle(Theme.tertiary);Spacer();SmallButton("plus",Self.make){lib.panel = .create}}.padding(.leading,12).contentShape(Rectangle()).modifier(SmartFolderMenu(lib:lib,folder:nil)).modifier(BrowserPlaylistDrop(lib:lib,shelf:"root"))
                LazyVStack(alignment:.leading,spacing:2) {
                    ForEach(branches.showing(lib.lists,lib.opened)) {row in
                        if row.rule {Rule().padding(.vertical,6)}
                        else {
                            entry(row.list.shown,row.id,SongLists.icon(row.list),row.depth,folder:row.list.kind==1)
                        }
                    }
                }
            }.padding(10)
        }
    }
}

struct NuMark: Shape {
    static let size = CGSize(width:37.5, height:19.5)
    func path(in rect: CGRect) -> Path {
        func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x:x, y:y) }
        var path = Path()
        path.addLines([at(0, 0), at(6, 0), at(12.5, 11), at(12.5, 0), at(18, 0), at(18, 19), at(12, 19), at(5.5, 8), at(5.5, 19), at(0, 19)])
        path.closeSubpath()
        func bowl(_ wide: CGFloat, _ deep: CGFloat, _ way: CGFloat) {
            let bend = 0.5522847, middle = at(28.5, 10.5 + deep)
            path.addCurve(to:middle, control1:at(28.5 - way * wide, 10.5 + deep * bend), control2:at(28.5 - way * wide * bend, 10.5 + deep))
            path.addCurve(to:at(28.5 + way * wide, 10.5), control1:at(28.5 + way * wide * bend, 10.5 + deep), control2:at(28.5 + way * wide, 10.5 + deep * bend))
        }
        path.move(to:at(19.5, 0))
        path.addLine(to:at(25, 0))
        path.addLine(to:at(25, 10.5))
        bowl(3.5, 3.75, 1)
        path.addLine(to:at(32, 0))
        path.addLine(to:at(37.5, 0))
        path.addLine(to:at(37.5, 10.5))
        bowl(9, 9, -1)
        path.closeSubpath()
        return path.applying(CGAffineTransform(translationX:rect.minX, y:rect.minY).scaledBy(x:rect.width / 37.5, y:rect.height / 19.5))
    }
}
