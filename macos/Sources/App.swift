import AppKit
import SwiftUI

@MainActor final class DisplayState: ObservableObject {
    @Published var visible = true
    @Published var pinned = false
}

private final class BoardPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

@MainActor private final class AppController: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let board = BoardModel()
    private let display = DisplayState()
    private var panel: BoardPanel!
    private var preferences: NSWindow?
    private var menuItem: NSStatusItem?
    private var placementGeneration = 0
    private var wantedHeight: CGFloat = 146
    private var demo: Bool { smoke || CommandLine.arguments.contains("--demo") }
    private var smoke: Bool { CommandLine.arguments.contains("--smoke") }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let frame = NSRect(x: 0, y: 0, width: 336, height: wantedHeight)
        panel = BoardPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel],
                           backing: .buffered, defer: false)
        panel.title = "PinkBoard"
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.fullScreenNone]
        panel.animationBehavior = .none
        panel.contentView = NSHostingView(rootView: BoardView(
            board: board, display: display,
            measured: { [weak self] in self?.resize(to: $0) },
            settings: { [weak self] in self?.openSettings() },
            hide: { [weak self] in self?.hide() }
        ))
        applyLevel(demo)
        placeOnScreen()
        installMenus()
        panel.orderFrontRegardless()
        if demo {
            board.demo(Self.samples)
        } else {
            restoreLevel()
            board.start(environment: ProcessInfo.processInfo.environment)
        }
        if smoke {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.9) { self.firstSmoke() }
        }
    }

    func applicationDidChangeScreenParameters(_ notification: Notification) {
        guard panel != nil else { return }
        if panel.screen == nil { placeOnScreen() } else { resize(to: wantedHeight, animated: false) }
    }

    private func placeOnScreen() {
        guard let area = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame else { return }
        let width = min(336, area.width)
        panel.setFrame(NSRect(x: max(area.minX, area.maxX - width - 16), y: area.minY + 16,
                              width: width, height: min(wantedHeight, max(1, area.height - 32))), display: true)
    }

    // Keep the bottom edge where the user left it, even during a growing snapshot.
    private func resize(to height: CGFloat, animated: Bool = true) {
        wantedHeight = ceil(max(146, height))
        guard panel != nil, let area = (panel.screen ?? NSScreen.main)?.visibleFrame else { return }
        let live = panel.frame
        let width = min(336, area.width)
        let x = max(area.minX, min(live.minX, area.maxX - width))
        let y = max(area.minY, min(live.minY, area.maxY - min(146, area.height)))
        let cap = max(1, area.maxY - y - 8)
        let next = NSRect(x: x, y: y, width: width, height: min(wantedHeight, cap))
        guard next != live else { return }
        if animated && panel.isVisible && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.23
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().setFrame(next, display: true)
            }
        } else {
            panel.setFrame(next, display: true)
        }
    }

    private func installMenus() {
        let main = NSMenu()
        let appMenu = NSMenu()
        appMenu.addItem(item("Quit PinkBoard", action: #selector(quit), key: "q"))
        let appRoot = main.addItem(withTitle: "PinkBoard", action: nil, keyEquivalent: "")
        appRoot.submenu = appMenu
        let edit = NSMenu(title: "Edit")
        for (title, command, key) in [("Cut", "cut:", "x"), ("Copy", "copy:", "c"),
                                      ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a")] {
            edit.addItem(withTitle: title, action: Selector(command), keyEquivalent: key)
        }
        let editRoot = main.addItem(withTitle: "Edit", action: nil, keyEquivalent: "")
        editRoot.submenu = edit
        NSApp.mainMenu = main

        let status = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        if let url = Bundle.main.url(forResource: "BrandMark", withExtension: "png"), let mark = NSImage(contentsOf: url) {
            mark.size = NSSize(width: 18, height: 18)
            mark.isTemplate = true
            status.button?.image = mark
        } else {
            status.button?.image = NSImage(systemSymbolName: "checkmark.circle", accessibilityDescription: "PinkBoard")
        }
        status.button?.setAccessibilityLabel("PinkBoard")
        status.button?.toolTip = "PinkBoard"
        let menu = NSMenu()
        menu.addItem(item("Show / Hide Board", action: #selector(toggleBoard)))
        menu.addItem(item("Settings…", action: #selector(openSettings), key: ","))
        menu.addItem(.separator())
        menu.addItem(item("Quit PinkBoard", action: #selector(quit), key: "q"))
        status.menu = menu
        menuItem = status
    }

    private func item(_ title: String, action: Selector, key: String = "") -> NSMenuItem {
        let result = NSMenuItem(title: title, action: action, keyEquivalent: key)
        result.target = self
        return result
    }

    @objc private func quit() { NSApp.terminate(nil) }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let ready = board.prepareToTerminate { sender.terminate(nil) }
        // Keep the regular event loop running; retry once after the commit.
        return ready ? .terminateNow : .terminateCancel
    }

    private func hide() { display.visible = false; panel.orderOut(nil) }

    @objc private func toggleBoard() {
        if panel.isVisible { hide() } else { display.visible = true; panel.orderFrontRegardless() }
    }

    private func applyLevel(_ value: Bool) {
        display.pinned = value
        panel.isFloatingPanel = value
        panel.level = value ? .floating : .normal
    }

    private func restoreLevel() {
        let generation = placementGeneration
        Task { [weak self, settings = board.settings] in
            let pinned = await settings.alwaysOnTop()
            guard let self, self.placementGeneration == generation else { return }
            self.applyLevel(pinned)
        }
    }

    private func setLevel(_ value: Bool) async -> Bool {
        if demo { applyLevel(value); return true }
        placementGeneration &+= 1
        let generation = placementGeneration
        let saved = await board.settings.setAlwaysOnTop(value)
        guard generation == placementGeneration, saved else { return false }
        applyLevel(value)
        return true
    }

    @objc private func openSettings() {
        NSApp.activate(ignoringOtherApps: true)
        if let preferences { preferences.makeKeyAndOrderFront(nil); return }
        let form = SettingsForm()
        let view = SettingsView(board: board, display: display, form: form, demo: demo,
                                setLevel: { [weak self] value in
                                    guard let self else { return false }
                                    return await self.setLevel(value)
                                },
                                close: { [weak self] in self?.preferences?.performClose(nil) })
        let window = NSWindow(contentViewController: NSHostingController(rootView: view))
        window.title = "PinkBoard Settings"
        window.styleMask = [.titled, .closable]
        window.level = .floating
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        preferences = window
        window.makeKeyAndOrderFront(nil)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        sender !== preferences || !board.saving
    }

    func windowWillClose(_ notification: Notification) {
        if notification.object as? NSWindow === preferences {
            board.cancelVerification()
            preferences = nil
        }
    }

    private static let samples = BoardSnapshot(tasks: [
        BoardTask(id: "demo:build", content: "Build the native macOS client", difficulty: .hard,
                  progress: 68, completed: false, model: "Astra 6.2", thinkingLevel: "Max",
                  currentStep: "Running window tests"),
        BoardTask(id: "demo:review", content: "Review the connection flow and reconnect behavior",
                  difficulty: .medium, progress: 32, completed: false, model: nil, thinkingLevel: nil,
                  currentStep: "Checking snapshot recovery"),
        BoardTask(id: "demo:compat", content: "Verify the existing board protocol", difficulty: .easy,
                  progress: 100, completed: true, model: nil, thinkingLevel: nil, currentStep: nil)
    ])

    private func check(_ result: Bool, _ name: String) {
        if !result { fputs("FAIL: \(name)\n", stderr); exit(2) }
        print("PASS: \(name)")
    }

    // Drive the scroll view owned by this synthetic window, not the system mouse.
    private func checkScrolledContent() {
        func scroller(in view: NSView) -> NSScrollView? {
            if let scroll = view as? NSScrollView, let document = scroll.documentView,
               document.frame.height > scroll.contentView.bounds.height + 30 { return scroll }
            for child in view.subviews {
                if let result = scroller(in: child) { return result }
            }
            return nil
        }
        guard let root = panel.contentView, let scroll = scroller(in: root),
              let document = scroll.documentView else {
            print("SKIP: this SwiftUI version exposes no native scroll view")
            return
        }
        let clip = scroll.contentView
        let old = clip.bounds.origin
        let tailY = document.isFlipped ? document.frame.maxY - clip.bounds.height : document.frame.minY
        clip.scroll(to: NSPoint(x: old.x, y: tailY))
        scroll.reflectScrolledClipView(clip)
        check(abs(clip.bounds.minY - tailY) <= 2 && abs(clip.bounds.minY - old.y) > 20,
              "native scroll reaches the tail")
        clip.scroll(to: old)
        scroll.reflectScrolledClipView(clip)
    }

    private func firstSmoke() {
        guard let area = panel.screen?.visibleFrame else { check(false, "screen"); return }
        check(panel.isVisible && !panel.isKeyWindow && !panel.canBecomeKey, "nonactivating window")
        check(panel.frame.height > 190 && panel.frame.width == min(336, area.width), "measured task layout")
        check(abs(panel.frame.minY - area.minY - 16) <= 1 && abs(panel.frame.maxX - area.maxX + 16) <= 1,
              "bottom-right anchor")
        check(panel.level == .floating && !panel.collectionBehavior.contains(.fullScreenAuxiliary)
                && !panel.collectionBehavior.contains(.canJoinAllSpaces), "ordinary-window floating level")
        applyLevel(false)
        check(panel.level == .normal, "Always on Top toggle")
        hide()
        check(!panel.isVisible && !display.visible, "hide")
        toggleBoard()
        check(panel.isVisible && !panel.isKeyWindow && display.visible, "show without focus")
        // Capture only our synthetic view; this never reads the user's screen.
        if let i = CommandLine.arguments.firstIndex(of: "--png"), CommandLine.arguments.indices.contains(i + 1) {
            let view = panel.contentView!
            let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
            if let bitmap {
                view.cacheDisplay(in: view.bounds, to: bitmap)
                let data = bitmap.representation(using: .png, properties: [:])
                do { try data?.write(to: URL(fileURLWithPath: CommandLine.arguments[i + 1])); check(data != nil, "demo PNG") }
                catch { check(false, "demo PNG") }
            } else { check(false, "demo bitmap") }
        }
        let baseline = panel.frame.minY
        let many = (0..<40).map {
            BoardTask(id: "smoke:\($0)", content: "Long synthetic task for the viewport cap", difficulty: .medium,
                      progress: 0, completed: false, model: nil, thinkingLevel: nil, currentStep: nil)
        }
        board.demo(BoardSnapshot(tasks: many))
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
            let maximum = area.maxY - baseline - 8
            self.check(abs(self.panel.frame.height - maximum) <= 1 && abs(self.panel.frame.minY - baseline) <= 1,
                       "tall list capped at work area")
            self.checkScrolledContent()
            self.board.demo(BoardSnapshot(tasks: []))
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
                self.check(self.panel.frame.height <= 148 && abs(self.panel.frame.minY - baseline) <= 1,
                           "empty board shrinks with a stable bottom edge")
                exit(0)
            }
        }
    }
}

@main private struct Main {
    @MainActor static func main() {
        if CommandLine.arguments.dropFirst().first == "--smoke-loopback" { bundledLoopbackSmoke() }
        let app = NSApplication.shared
        let controller = AppController()
        app.setActivationPolicy(.accessory)
        app.delegate = controller
        withExtendedLifetime(controller) { app.run() }
    }

    private static func bundledLoopbackSmoke() -> Never {
        let args = CommandLine.arguments
        guard args.count == 3, Bundle.main.bundleIdentifier == "app.pinkboard.desktop",
              let origin = BoardOrigin(args[2]), origin.eventsURL.scheme == "http",
              origin.eventsURL.host == "127.0.0.1", origin.eventsURL.port != nil else {
            fputs("FAIL: pass a port on the IPv4 loopback fixture to the bundled executable\n", stderr)
            exit(2)
        }
        // Bypass preferences and AppKit. Use only the bundled transport policy
        // and a fixed synthetic token to verify an authenticated local snapshot.
        Task {
            do {
                let result = try await BoardFeed.verify(BoardCredentials(origin: origin, token: "fixture-valid"))
                guard result.tasks.first?.currentStep == "Running tests" else { exit(2) }
                print("PASS: signed app bundle receives the local authenticated snapshot")
                exit(0)
            } catch {
                fputs("FAIL: packaged loopback transport: \(error)\n", stderr)
                exit(2)
            }
        }
        dispatchMain()
    }
}
