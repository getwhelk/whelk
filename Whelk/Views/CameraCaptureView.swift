import AVFoundation
import SwiftUI

#if canImport(UIKit)
  import UIKit
#endif
#if canImport(AppKit)
  import AppKit
#endif

struct CameraCaptureView: View {
  var onCapture: (Data) -> Void

  @Environment(\.dismiss) private var dismiss
  @State private var status: Status = .checking

  enum Status: Equatable {
    case checking
    case ready
    case denied
    case unavailable
  }

  var body: some View {
    NavigationStack {
      content
        .navigationTitle("Take Photo")
        .inlineNavigationTitle()
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Cancel") { dismiss() }
          }
        }
        .task { await resolveStatus() }
    }
    #if os(macOS)
      .frame(minWidth: 480, idealWidth: 540, minHeight: 420, idealHeight: 520)
    #endif
  }

  @ViewBuilder private var content: some View {
    switch status {
    case .checking:
      ProgressView()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    case .ready:
      #if os(iOS) || os(macOS)
        CameraCaptureRepresentable { data in
          onCapture(data)
          dismiss()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .ignoresSafeArea(edges: .bottom)
      #else
        fallback
      #endif
    case .denied:
      ContentUnavailableView {
        Label("Camera access is off", systemImage: "camera.fill")
      } description: {
        Text(
          "Whelk needs the camera to take a photo. Turn it on in Settings, or cancel and attach a photo from your library instead."
        )
      }
    case .unavailable:
      fallback
    }
  }

  private var fallback: some View {
    ContentUnavailableView {
      Label("No camera here", systemImage: "camera.fill")
    } description: {
      Text("This device has no camera. Cancel and attach a photo from your library instead.")
    }
  }

  private func resolveStatus() async {
    #if os(iOS) || os(macOS)
      guard AVCaptureDevice.default(for: .video) != nil else {
        status = .unavailable
        return
      }
      switch AVCaptureDevice.authorizationStatus(for: .video) {
      case .authorized:
        status = .ready
      case .notDetermined:
        status = await AVCaptureDevice.requestAccess(for: .video) ? .ready : .denied
      case .denied, .restricted:
        status = .denied
      @unknown default:
        status = .denied
      }
    #else
      status = .unavailable
    #endif
  }
}

#if os(iOS)
  private struct CameraCaptureRepresentable: UIViewControllerRepresentable {
    var onCapture: (Data) -> Void

    func makeUIViewController(context: Context) -> CameraCaptureViewController {
      let controller = CameraCaptureViewController()
      controller.onCapture = onCapture
      return controller
    }

    func updateUIViewController(_ controller: CameraCaptureViewController, context: Context) {}
  }

  final class CameraCaptureViewController: UIViewController, AVCapturePhotoCaptureDelegate {
    var onCapture: ((Data) -> Void)?

    private let session = AVCaptureSession()
    private let output = AVCapturePhotoOutput()
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private let sessionQueue = DispatchQueue(label: "app.whelk.camera.session")
    private let shutter = UIButton(type: .system)
    private var didCapture = false

    override func viewDidLoad() {
      super.viewDidLoad()
      view.backgroundColor = .black
      configureSession()
      configureShutter()
    }

    private func configureSession() {
      session.sessionPreset = .photo
      guard let device = AVCaptureDevice.default(for: .video),
        let input = try? AVCaptureDeviceInput(device: device),
        session.canAddInput(input), session.canAddOutput(output)
      else { return }
      session.addInput(input)
      session.addOutput(output)

      let layer = AVCaptureVideoPreviewLayer(session: session)
      layer.videoGravity = .resizeAspectFill
      layer.frame = view.layer.bounds
      view.layer.addSublayer(layer)
      previewLayer = layer
    }

    private func configureShutter() {
      shutter.translatesAutoresizingMaskIntoConstraints = false
      shutter.setImage(
        UIImage(systemName: "camera.circle.fill")?.withConfiguration(
          UIImage.SymbolConfiguration(pointSize: 64)), for: .normal)
      shutter.tintColor = .white
      shutter.accessibilityLabel = String(localized: "Take Photo")
      shutter.addTarget(self, action: #selector(capture), for: .touchUpInside)
      view.addSubview(shutter)
      NSLayoutConstraint.activate([
        shutter.centerXAnchor.constraint(equalTo: view.centerXAnchor),
        shutter.bottomAnchor.constraint(
          equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -24),
      ])
    }

    @objc private func capture() {
      guard !didCapture else { return }
      output.capturePhoto(with: AVCapturePhotoSettings(), delegate: self)
    }

    override func viewWillAppear(_ animated: Bool) {
      super.viewWillAppear(animated)
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if !session.isRunning { session.startRunning() }
      }
    }

    override func viewWillDisappear(_ animated: Bool) {
      super.viewWillDisappear(animated)
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
    }

    override func viewDidLayoutSubviews() {
      super.viewDidLayoutSubviews()
      previewLayer?.frame = view.layer.bounds
    }

    nonisolated func photoOutput(
      _ output: AVCapturePhotoOutput,
      didFinishProcessingPhoto photo: AVCapturePhoto,
      error: Error?
    ) {
      guard let data = photo.fileDataRepresentation() else { return }
      MainActor.assumeIsolated { handleCapture(data) }
    }

    private func handleCapture(_ data: Data) {
      guard !didCapture else { return }
      didCapture = true
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
      onCapture?(data)
    }
  }
#endif

#if os(macOS)
  private struct CameraCaptureRepresentable: NSViewControllerRepresentable {
    var onCapture: (Data) -> Void

    func makeNSViewController(context: Context) -> CameraCaptureViewController {
      let controller = CameraCaptureViewController()
      controller.onCapture = onCapture
      return controller
    }

    func updateNSViewController(_ controller: CameraCaptureViewController, context: Context) {}
  }

  final class CameraCaptureViewController: NSViewController, AVCapturePhotoCaptureDelegate {
    var onCapture: ((Data) -> Void)?

    private let session = AVCaptureSession()
    private let output = AVCapturePhotoOutput()
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private let sessionQueue = DispatchQueue(label: "app.whelk.camera.session")
    private let shutter = NSButton()
    private var didCapture = false

    override func loadView() {
      let view = NSView()
      view.wantsLayer = true
      view.layer?.backgroundColor = CGColor(gray: 0, alpha: 1)
      self.view = view
    }

    override func viewDidLoad() {
      super.viewDidLoad()
      configureSession()
      configureShutter()
    }

    private func configureSession() {
      session.sessionPreset = .photo
      guard let device = AVCaptureDevice.default(for: .video),
        let input = try? AVCaptureDeviceInput(device: device),
        session.canAddInput(input), session.canAddOutput(output)
      else { return }
      session.addInput(input)
      session.addOutput(output)

      let layer = AVCaptureVideoPreviewLayer(session: session)
      layer.videoGravity = .resizeAspectFill
      layer.frame = view.bounds
      layer.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
      view.layer?.addSublayer(layer)
      previewLayer = layer
    }

    private func configureShutter() {
      shutter.translatesAutoresizingMaskIntoConstraints = false
      shutter.title = ""
      shutter.image = NSImage(
        systemSymbolName: "camera.circle.fill",
        accessibilityDescription: String(localized: "Take Photo"))
      shutter.imageScaling = .scaleProportionallyUpOrDown
      shutter.isBordered = false
      shutter.target = self
      shutter.action = #selector(capture)
      view.addSubview(shutter)
      NSLayoutConstraint.activate([
        shutter.centerXAnchor.constraint(equalTo: view.centerXAnchor),
        shutter.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -24),
        shutter.widthAnchor.constraint(equalToConstant: 56),
        shutter.heightAnchor.constraint(equalToConstant: 56),
      ])
    }

    @objc private func capture() {
      guard !didCapture else { return }
      output.capturePhoto(with: AVCapturePhotoSettings(), delegate: self)
    }

    override func viewWillAppear() {
      super.viewWillAppear()
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if !session.isRunning { session.startRunning() }
      }
    }

    override func viewWillDisappear() {
      super.viewWillDisappear()
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
    }

    nonisolated func photoOutput(
      _ output: AVCapturePhotoOutput,
      didFinishProcessingPhoto photo: AVCapturePhoto,
      error: Error?
    ) {
      guard let data = photo.fileDataRepresentation() else { return }
      MainActor.assumeIsolated { handleCapture(data) }
    }

    private func handleCapture(_ data: Data) {
      guard !didCapture else { return }
      didCapture = true
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
      onCapture?(data)
    }
  }
#endif
