#if os(macOS)
  import AppKit
  import CoreGraphics
  import ScreenCaptureKit
  import SwiftUI
  import WhelkKit

  enum ScreenCaptureError: Error {
    case permissionDenied
    case nothingToCapture
    case cancelled
    case failed
  }

  @MainActor
  enum ScreenCapture {
    static func captureActiveWindow() async throws -> MessageAttachment {
      try requireAuthorization()
      let content = try await shareableContent()
      guard let window = frontmostWindow(in: content) else {
        throw ScreenCaptureError.nothingToCapture
      }
      let filter = SCContentFilter(desktopIndependentWindow: window)
      let image = try await capture(filter: filter)
      return attachment(from: image, title: window.title)
    }

    static func captureRegion() async throws -> MessageAttachment {
      try requireAuthorization()
      guard let selection = await ScreenRegionPicker.pick() else {
        throw ScreenCaptureError.cancelled
      }
      let content = try await shareableContent()
      guard
        let display = content.displays.first(where: { $0.displayID == selection.displayID })
          ?? content.displays.first
      else {
        throw ScreenCaptureError.nothingToCapture
      }
      let filter = SCContentFilter(
        display: display,
        excludingApplications: currentApplication(in: content),
        exceptingWindows: []
      )
      let configuration = SCStreamConfiguration()
      configuration.sourceRect = selection.sourceRect
      configuration.width = selection.pixelWidth
      configuration.height = selection.pixelHeight
      configuration.showsCursor = false
      let image = try await capture(filter: filter, configuration: configuration)
      return attachment(from: image, title: nil)
    }

    private static func requireAuthorization() throws {
      guard CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() else {
        throw ScreenCaptureError.permissionDenied
      }
    }

    private static func shareableContent() async throws -> SCShareableContent {
      do {
        return try await SCShareableContent.excludingDesktopWindows(
          false, onScreenWindowsOnly: true)
      } catch {
        throw ScreenCaptureError.permissionDenied
      }
    }

    private static func capture(
      filter: SCContentFilter, configuration: SCStreamConfiguration? = nil
    ) async throws -> CGImage {
      let configuration =
        configuration
        ?? {
          let configuration = SCStreamConfiguration()
          let scale = CGFloat(filter.pointPixelScale)
          configuration.width = Int((filter.contentRect.width * scale).rounded())
          configuration.height = Int((filter.contentRect.height * scale).rounded())
          configuration.showsCursor = false
          return configuration
        }()
      do {
        return try await SCScreenshotManager.captureImage(
          contentFilter: filter, configuration: configuration)
      } catch {
        throw ScreenCaptureError.failed
      }
    }

    private static func frontmostWindow(in content: SCShareableContent) -> SCWindow? {
      let ownBundleID = Bundle.main.bundleIdentifier
      let candidates = content.windows.filter { window in
        window.isOnScreen && window.windowLayer == 0
          && window.frame.width > 1 && window.frame.height > 1
          && window.owningApplication?.bundleIdentifier != ownBundleID
      }
      let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier
      if let active = candidates.first(where: { $0.owningApplication?.processID == frontPID }) {
        return active
      }
      return candidates.first
    }

    private static func currentApplication(in content: SCShareableContent) -> [SCRunningApplication]
    {
      let ownBundleID = Bundle.main.bundleIdentifier
      return content.applications.filter { $0.bundleIdentifier == ownBundleID }
    }

    private static func attachment(from image: CGImage, title: String?) -> MessageAttachment {
      let representation = NSBitmapImageRep(cgImage: image)
      let data = representation.representation(using: .png, properties: [:]) ?? Data()
      let base = (title?.isEmpty == false) ? title! : "Screenshot"
      return imageAttachmentForUpload(
        data: data, mimeType: "image/png", filename: "\(base).png")
    }
  }

  @MainActor
  private final class ScreenRegionPicker: NSObject {
    private var window: NSPanel?
    private var continuation: CheckedContinuation<Selection?, Never>?
    private let overlay = RegionOverlayView()

    struct Selection: Sendable {
      let displayID: CGDirectDisplayID
      let sourceRect: CGRect
      let pixelWidth: Int
      let pixelHeight: Int
    }

    static func pick() async -> Selection? {
      let picker = ScreenRegionPicker()
      return await picker.run()
    }

    private func run() async -> Selection? {
      await withCheckedContinuation { continuation in
        self.continuation = continuation
        present()
      }
    }

    private func present() {
      let frame = NSScreen.screens.reduce(CGRect.null) { $0.union($1.frame) }
      let panel = NSPanel(
        contentRect: frame,
        styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered,
        defer: false
      )
      panel.level = .screenSaver
      panel.backgroundColor = .clear
      panel.isOpaque = false
      panel.hasShadow = false
      panel.ignoresMouseEvents = false
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
      overlay.frame = CGRect(origin: .zero, size: frame.size)
      overlay.windowOrigin = frame.origin
      overlay.onFinish = { [weak self] selection in self?.finish(selection) }
      panel.contentView = overlay
      self.window = panel
      NSApp.activate(ignoringOtherApps: true)
      panel.makeKeyAndOrderFront(nil)
      overlay.beginTracking()
    }

    private func finish(_ selection: Selection?) {
      window?.orderOut(nil)
      window = nil
      continuation?.resume(returning: selection)
      continuation = nil
    }
  }

  private final class RegionOverlayView: NSView {
    var windowOrigin: CGPoint = .zero
    var onFinish: ((ScreenRegionPicker.Selection?) -> Void)?
    private var start: CGPoint?
    private var current: CGPoint?

    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { false }

    func beginTracking() {
      window?.makeFirstResponder(self)
      NSCursor.crosshair.set()
    }

    override func resetCursorRects() {
      addCursorRect(bounds, cursor: .crosshair)
    }

    override func mouseDown(with event: NSEvent) {
      start = convert(event.locationInWindow, from: nil)
      current = start
      needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
      current = convert(event.locationInWindow, from: nil)
      needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
      current = convert(event.locationInWindow, from: nil)
      guard let rect = selectionRect(), rect.width > 2, rect.height > 2 else {
        onFinish?(nil)
        return
      }
      let global = CGRect(
        x: rect.minX + windowOrigin.x,
        y: rect.minY + windowOrigin.y,
        width: rect.width,
        height: rect.height
      )
      let center = CGPoint(x: global.midX, y: global.midY)
      let screen = NSScreen.screens.first { $0.frame.contains(center) } ?? NSScreen.main
      guard let screen else {
        onFinish?(nil)
        return
      }
      let key = NSDeviceDescriptionKey("NSScreenNumber")
      let displayID =
        (screen.deviceDescription[key] as? NSNumber).map { CGDirectDisplayID($0.uint32Value) }
        ?? CGDirectDisplayID(0)
      let scale = screen.backingScaleFactor
      let local = CGRect(
        x: global.minX - screen.frame.minX,
        y: screen.frame.maxY - global.maxY,
        width: global.width,
        height: global.height
      )
      onFinish?(
        ScreenRegionPicker.Selection(
          displayID: displayID,
          sourceRect: local,
          pixelWidth: Int((local.width * scale).rounded()),
          pixelHeight: Int((local.height * scale).rounded())
        ))
    }

    override func keyDown(with event: NSEvent) {
      if event.keyCode == 53 {
        onFinish?(nil)
      } else {
        super.keyDown(with: event)
      }
    }

    private func selectionRect() -> CGRect? {
      guard let start, let current else { return nil }
      return CGRect(
        x: min(start.x, current.x),
        y: min(start.y, current.y),
        width: abs(start.x - current.x),
        height: abs(start.y - current.y)
      )
    }

    override func draw(_ dirtyRect: CGRect) {
      guard let rect = selectionRect() else { return }
      NSColor(WhelkColor.accent).setStroke()
      let path = NSBezierPath(rect: rect)
      path.lineWidth = 2
      path.stroke()
    }
  }
#endif
