#if os(macOS)
  import AppKit
  import Carbon.HIToolbox
  import SwiftUI

  extension Notification.Name {
    static let whelkMenuBarPanelDidOpen = Notification.Name("whelk.menuBarPanelDidOpen")
  }

  @MainActor
  final class MenuBarPanelController: NSObject, NSWindowDelegate {
    private var statusItem: NSStatusItem?
    private var panel: NSPanel?
    private var hotKey: EventHotKeyRef?
    private var hotKeyHandler: EventHandlerRef?
    private var defaultsObserver: NSObjectProtocol?
    private let environment: AppEnvironment

    init(environment: AppEnvironment) {
      self.environment = environment
      super.init()
    }

    func install() {
      guard statusItem == nil else { return }
      let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
      item.button?.image = Self.menuBarMarkImage()
      item.button?.target = self
      item.button?.action = #selector(toggle)
      statusItem = item
      applyQuickChatSettings()
      defaultsObserver = NotificationCenter.default.addObserver(
        forName: UserDefaults.didChangeNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated { self?.applyQuickChatSettings() }
      }
    }

    private static func enabled(_ key: String) -> Bool {
      UserDefaults.standard.object(forKey: key) as? Bool ?? true
    }

    private func applyQuickChatSettings() {
      if Self.enabled(SettingsKeys.quickChatHotKey) {
        registerHotKey()
      } else {
        unregisterHotKey()
        environment.quickChatShortcutTaken = false
      }
      panel?.level = Self.enabled(SettingsKeys.quickChatFloats) ? .floating : .normal
    }

    private func registerHotKey() {
      guard hotKey == nil else { return }
      var pressed = EventTypeSpec(
        eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
      InstallEventHandler(
        GetApplicationEventTarget(),
        { _, _, context in
          guard let context else { return noErr }
          let controller = Unmanaged<MenuBarPanelController>.fromOpaque(context)
            .takeUnretainedValue()
          MainActor.assumeIsolated { controller.toggle() }
          return noErr
        }, 1, &pressed, Unmanaged.passUnretained(self).toOpaque(), &hotKeyHandler)
      let status = RegisterEventHotKey(
        UInt32(kVK_Space), UInt32(controlKey | optionKey),
        EventHotKeyID(signature: OSType(0x5748_4C4B), id: 1),
        GetApplicationEventTarget(), 0, &hotKey)
      if status != noErr { unregisterHotKey() }
      environment.quickChatShortcutTaken = status != noErr
    }

    private func unregisterHotKey() {
      if let hotKey { UnregisterEventHotKey(hotKey) }
      if let hotKeyHandler { RemoveEventHandler(hotKeyHandler) }
      hotKey = nil
      hotKeyHandler = nil
    }

    private static let menuBarLabel = String(
      localized: "Whelk quick chat",
      comment: "The accessibility label VoiceOver reads for the menu bar item."
    )

    private static func menuBarMarkImage() -> NSImage {
      let side: CGFloat = 18
      let image = NSImage(size: NSSize(width: side, height: side), flipped: true) { rect in
        let markRect = rect.insetBy(dx: 1.5, dy: 1.5)
        let bezier = NSBezierPath(cgPath: WhelkMarkShape(form: .reduced).path(in: markRect).cgPath)
        bezier.lineWidth = 1.7
        bezier.lineCapStyle = .round
        bezier.lineJoinStyle = .round
        NSColor(WhelkColor.foreground).setStroke()
        bezier.stroke()
        return true
      }
      image.isTemplate = true
      image.accessibilityDescription = Self.menuBarLabel
      return image
    }

    func uninstall() {
      unregisterHotKey()
      if let defaultsObserver { NotificationCenter.default.removeObserver(defaultsObserver) }
      defaultsObserver = nil
      if let statusItem {
        NSStatusBar.system.removeStatusItem(statusItem)
      }
      statusItem = nil
      panel?.close()
      panel = nil
    }

    @objc private func toggle() {
      if let panel, panel.isVisible {
        panel.orderOut(nil)
      } else {
        show()
      }
    }

    private func show() {
      let panel = panel ?? makePanel()
      self.panel = panel
      panel.level = Self.enabled(SettingsKeys.quickChatFloats) ? .floating : .normal
      guard let button = statusItem?.button, let screen = button.window?.screen else {
        panel.center()
        panel.makeKeyAndOrderFront(nil)
        return
      }
      panel.setFrameTopLeftPoint(anchor(below: button, on: screen, panel: panel))
      panel.makeKeyAndOrderFront(nil)
      NotificationCenter.default.post(name: .whelkMenuBarPanelDidOpen, object: nil)
    }

    private func makePanel() -> NSPanel {
      let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 420, height: 560),
        styleMask: [.titled, .closable, .fullSizeContentView, .nonactivatingPanel],
        backing: .buffered,
        defer: false
      )
      panel.titleVisibility = .hidden
      panel.titlebarAppearsTransparent = true
      panel.isFloatingPanel = true
      panel.level = .floating
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      panel.hidesOnDeactivate = false
      panel.isReleasedWhenClosed = false
      panel.delegate = self
      let hosting = NSHostingView(
        rootView: MenuBarChatView().environment(environment).toggleStyle(.ledger)
      )
      hosting.sizingOptions = []
      panel.contentView = hosting
      return panel
    }

    private func anchor(below button: NSStatusBarButton, on screen: NSScreen, panel: NSPanel)
      -> NSPoint
    {
      guard let buttonWindow = button.window else {
        return NSPoint(x: screen.visibleFrame.midX, y: screen.visibleFrame.maxY)
      }
      let buttonFrame = buttonWindow.frame
      let width = panel.frame.width
      let centered = buttonFrame.midX - width / 2
      let clamped = min(
        max(centered, screen.visibleFrame.minX + 8),
        screen.visibleFrame.maxX - width - 8
      )
      return NSPoint(x: clamped, y: buttonFrame.minY - 6)
    }
  }
#endif
