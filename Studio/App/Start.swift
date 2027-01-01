import AppKit
import SwiftUI
import StudioKit

@main struct StudioApp {
    @MainActor static func main() throws {
        signal(SIGPIPE, SIG_IGN)
        Region.settle()
        try Edition.prepare(making:!CommandLine.arguments.contains("--check-studio"))
        LoadLock.follow()
        if CommandLine.arguments.contains("--check-studio") { exit(ShipCheck.run()) }
        let app=NSApplication.shared
        let preview=CommandLine.arguments.contains("--preview")
        if preview { app.setActivationPolicy(.prohibited) }
        app.appearance=NSAppearance(named:.darkAqua)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        StudioCovers.asyncLookup = {path,fallback in await TrackArt.load(path,fallback,width:680)}
        let delegate=AppDelegate()
        app.delegate=delegate
        if preview {
            try delegate.openStudio(preview:true)
            return
        }
        #if !STUDIO_RELEASE
        app.setActivationPolicy(.regular)
        try delegate.openStudio(preview:false)
        app.activate(ignoringOtherApps:true)
        #endif
        // Respect the activation and hidden state supplied by Launch Services.
        withExtendedLifetime(delegate){app.run()}
    }
}

@MainActor final class AppDelegate:NSObject,NSApplicationDelegate,NSMenuItemValidation,NSWindowDelegate {
    private var library:Library?
    private var refresh:LibraryRefresh?
    private var window:NSWindow?
    private var opening=false

    func applicationDidBecomeActive(_ notification: Notification) {
        guard window == nil, !opening else {return}
        opening=true
        defer { opening=false }
        do { try openStudio(preview:false) }
        catch {
            let w=makeWindow()
            w.title=Edition.name
            w.contentView=NSHostingView(rootView:BrokenWindow(reason:error.localizedDescription))
            installMenu()
            w.makeKeyAndOrderFront(nil)
        }
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender:NSApplication)->Bool{true}
    func windowShouldClose(_ sender:NSWindow)->Bool{if !AboutGate.shared.leave() {NSApp.terminate(nil)};return false}
    func applicationShouldTerminate(_ sender:NSApplication)->NSApplication.TerminateReply {
        guard let reason=Self.busy(playing:library?.units.contains {$0.playing} == true,recording:Recorder.shared.running) else {return .terminateNow}
        let ask=NSAlert()
        ask.messageText=reason
        ask.addButton(withTitle:"Quit").keyEquivalent=""
        ask.addButton(withTitle:"Cancel").keyEquivalent="\u{1b}"
        return ask.runModal() == .alertFirstButtonReturn ? .terminateNow:.terminateCancel
    }
    static func busy(playing:Bool,recording:Bool)->String? {
        playing ? "A deck is playing. Quit anyway?":recording ? "A recording is running. Quit anyway?":nil
    }
    func applicationWillTerminate(_ notification:Notification){Recorder.shared.finish();library?.resume?.finish()}

    private func installMenu() {
        let menu=NSMenu()
        func section(_ name:String) -> NSMenu {
            let item=NSMenuItem(), sub=NSMenu(title:name)
            item.submenu=sub
            menu.addItem(item)
            return sub
        }
        let main=section("NU CRATE")
        main.addItem(withTitle:"About NU CRATE",action:#selector(about(_:)),keyEquivalent:"").target=self
        if library != nil {main.addItem(withTitle:"Settings…",action:#selector(settings(_:)),keyEquivalent:",").target=self}
        main.addItem(withTitle:"Hide NU CRATE",action:#selector(NSApplication.hide(_:)),keyEquivalent:"h")
        main.addItem(withTitle:"Hide Others",action:#selector(NSApplication.hideOtherApplications(_:)),keyEquivalent:"h").keyEquivalentModifierMask=[.command,.option]
        main.addItem(withTitle:"Show All",action:#selector(NSApplication.unhideAllApplications(_:)),keyEquivalent:"")
        main.addItem(withTitle:"Quit NU CRATE",action:#selector(NSApplication.terminate(_:)),keyEquivalent:"q")
        if library != nil {
            let file=section("File")
            file.addItem(withTitle:"Add Tracks…",action:#selector(addSongs(_:)),keyEquivalent:"o").target=self
            file.addItem(withTitle:"Save Playlist as File…",action:#selector(saveList(_:)),keyEquivalent:"").target=self
        }
        let edit=section("Edit")
        for (label,action,key) in [("Undo",Selector(("undo:")),"z"),("Cut",#selector(NSText.cut(_:)),"x"),("Copy",#selector(NSText.copy(_:)),"c"),("Paste",#selector(NSText.paste(_:)),"v"),("Select All",#selector(NSText.selectAll(_:)),"a")] {
            edit.addItem(withTitle:label,action:action,keyEquivalent:key)
        }
        if library != nil {
            let view=section("View")
            for (label,command,tag) in [("Larger Rows","rows.larger",1),("Smaller Rows","rows.smaller",-1)] {
                let item=view.addItem(withTitle:label,action:#selector(sizeRows(_:)),keyEquivalent:"")
                item.target=self
                item.tag=tag
                KeyboardPlans.shared.follow(item,command)
            }
        }
        if library != nil {
            let own=section("Library")
            own.addItem(withTitle:"Refresh Library",action:#selector(refreshLibrary(_:)),keyEquivalent:"r").target=self
            own.addItem(withTitle:"Check Library",action:#selector(checkLibrary(_:)),keyEquivalent:"").target=self
        }
        let windows=section("Window")
        windows.addItem(withTitle:"Close",action:#selector(NSWindow.performClose(_:)),keyEquivalent:"w")
        windows.addItem(withTitle:"Minimize",action:#selector(NSWindow.performMiniaturize(_:)),keyEquivalent:"m")
        windows.addItem(withTitle:"Zoom",action:#selector(NSWindow.performZoom(_:)),keyEquivalent:"")
        windows.addItem(withTitle:"Full Screen",action:#selector(NSWindow.toggleFullScreen(_:)),keyEquivalent:"f").keyEquivalentModifierMask=[.command,.control]
        if library != nil {section("Help").addItem(withTitle:"Introduction",action:#selector(introduce(_:)),keyEquivalent:"").target=self}
        NSApp.mainMenu=menu
    }
    func validateMenuItem(_ menuItem:NSMenuItem)->Bool {
        if menuItem.action == #selector(sizeRows(_:)) {
            guard let library, library.panel == nil || library.panel == .settings else {return false}
            return RowSize.next(from:RowSize.height,larger:menuItem.tag>0) != nil
        }
        if menuItem.action == #selector(about(_:)) {return true}
        guard library?.panel == nil else {return false}
        if menuItem.action == #selector(saveList(_:)) {return library.map(SongLists.savable) ?? false}
        return true
    }
    @objc private func about(_ sender:Any?) {AboutGate.shared.open()}
    @objc private func settings(_ sender:Any?) {library?.settings()}
    @objc private func introduce(_ sender:Any?) {if let library {IntroGate.shared.open(library)}}
    @objc private func addSongs(_ sender:Any?) {library?.chooseSongs()}
    @objc private func saveList(_ sender:Any?) {if let library, let shelf=library.shelf {SongLists.save(shelf,library)}}
    @objc private func sizeRows(_ sender:NSMenuItem) {RowSize.step(larger:sender.tag>0)}
    @objc private func refreshLibrary(_ sender:Any?) {refresh?.check(asked:true)}
    @objc private func checkLibrary(_ sender:Any?) {library?.choose(Upkeep.folder)}
    private func makeWindow()->NSWindow {
        let window=NSWindow(contentRect:NSRect(x:0,y:0,width:1480,height:946),styleMask:[.titled,.closable,.resizable,.miniaturizable,.fullSizeContentView],backing:.buffered,defer:false)
        window.titlebarAppearsTransparent=true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        window.isMovableByWindowBackground=false
        window.title=Edition.name
        window.delegate=self
        window.backgroundColor = .black
        window.isReleasedWhenClosed=false
        self.window=window
        window.center()
        if let room=(window.screen ?? NSScreen.main)?.visibleFrame,!room.contains(window.frame) {window.setFrame(DeckRoom.placed(window.frame,in:room),display:false)}
        DeckRoom.shared.follow(window)
        return window
    }
    func openStudio(preview:Bool) throws {
        let restored=preview ? nil:DailyBackup.finish()
        if !preview {_=CodexLink.used}
        let lib=try Library()
        library=lib
        let root=NSHostingView(rootView:StudioHome(lib:lib).ignoresSafeArea(.container,edges:.top))
        root.safeAreaRegions=[]
        let window=makeWindow()
        window.contentView=root
        if preview {
            try ShipCheck.picture(lib,root,window)
            return
        }
        installMenu()
        window.makeKeyAndOrderFront(nil)
        Publishing.shared.settle(lib)
        _=Turns.look(lib,Publishing.shared.last?.backup)
        refresh=LibraryRefresh(lib)
        lib.stick.look()
        refresh?.start()
        AddedScans.shared.start(lib)
        Arrivals.shared.start(lib)
        DailyBackup.shared.start(lib)
        if let restored {lib.hint(restored)}
        DispatchQueue.main.asyncAfter(deadline:.now()+8) { [weak lib] in if let lib {lib.covers?.resume(in:lib);lib.files?.resume(in:lib)} }
        StemFetch.shared.follow()
        Updates.shared.start(lib)
        MidiCenter.shared.start(lib)
    }
}
