import AVFoundation
import SwiftUI

#if canImport(UIKit)
  import UIKit
#endif
#if canImport(AppKit)
  import AppKit
  import Vision
#endif

struct CodeScannerView: View {
  var title: LocalizedStringKey = "Scan to Pair"
  var hint: LocalizedStringKey = "Point the camera at the QR code your server shows."
  var deniedDescription: LocalizedStringKey =
    "Whelk needs the camera to scan a pairing QR. Turn it on in Settings, or cancel and paste the pairing code instead."
  var unavailableDescription: LocalizedStringKey =
    "This device has no camera to scan with. Cancel and paste the pairing code or its link instead."
  var onScan: (String) -> Void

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
        .navigationTitle(title)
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
        QRCaptureRepresentable(onScan: onScan)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .ignoresSafeArea(edges: .bottom)
          .overlay(alignment: .bottom) {
            Text(hint)
              .font(WhelkFont.text(.footnote))
              .foregroundStyle(WhelkColor.sealText)
              .padding(12)
              .background(.black.opacity(0.5), in: RoundedRectangle(cornerRadius: 4))
              .padding(.bottom, 24)
          }
      #else
        fallback
      #endif
    case .denied:
      ContentUnavailableView {
        Label("Camera access is off", systemImage: "camera.fill")
      } description: {
        Text(deniedDescription)
      }
    case .unavailable:
      fallback
    }
  }

  private var fallback: some View {
    ContentUnavailableView {
      Label("No camera here", systemImage: "camera.fill")
    } description: {
      Text(unavailableDescription)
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
  private struct QRCaptureRepresentable: UIViewControllerRepresentable {
    var onScan: (String) -> Void

    func makeUIViewController(context: Context) -> QRScannerViewController {
      let controller = QRScannerViewController()
      controller.onScan = onScan
      return controller
    }

    func updateUIViewController(_ controller: QRScannerViewController, context: Context) {}
  }

  final class QRScannerViewController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onScan: ((String) -> Void)?

    private let session = AVCaptureSession()
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private let sessionQueue = DispatchQueue(label: "app.whelk.qr-scanner.session")
    private var didScan = false

    override func viewDidLoad() {
      super.viewDidLoad()
      view.backgroundColor = .black
      configureSession()
    }

    private func configureSession() {
      guard let device = AVCaptureDevice.default(for: .video),
        let input = try? AVCaptureDeviceInput(device: device),
        session.canAddInput(input)
      else { return }
      session.addInput(input)

      let output = AVCaptureMetadataOutput()
      guard session.canAddOutput(output) else { return }
      session.addOutput(output)
      output.setMetadataObjectsDelegate(self, queue: .main)
      output.metadataObjectTypes = [.qr]

      let layer = AVCaptureVideoPreviewLayer(session: session)
      layer.videoGravity = .resizeAspectFill
      layer.frame = view.layer.bounds
      view.layer.addSublayer(layer)
      previewLayer = layer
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

    nonisolated func metadataOutput(
      _ output: AVCaptureMetadataOutput,
      didOutput metadataObjects: [AVMetadataObject],
      from connection: AVCaptureConnection
    ) {
      guard let object = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
        let value = object.stringValue
      else { return }
      MainActor.assumeIsolated { handleScan(value) }
    }

    private func handleScan(_ value: String) {
      guard !didScan else { return }
      didScan = true
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
      onScan?(value)
    }
  }
#endif

#if os(macOS)
  private struct QRCaptureRepresentable: NSViewControllerRepresentable {
    var onScan: (String) -> Void

    func makeNSViewController(context: Context) -> QRScannerViewController {
      let controller = QRScannerViewController()
      controller.onScan = onScan
      return controller
    }

    func updateNSViewController(_ controller: QRScannerViewController, context: Context) {}
  }

  final class QRScannerViewController: NSViewController,
    AVCaptureVideoDataOutputSampleBufferDelegate
  {
    var onScan: ((String) -> Void)?

    private let session = AVCaptureSession()
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private let sessionQueue = DispatchQueue(label: "app.whelk.qr-scanner.session")
    private var didScan = false

    override func loadView() {
      let view = NSView()
      view.wantsLayer = true
      view.layer?.backgroundColor = CGColor(gray: 0, alpha: 1)
      self.view = view
    }

    override func viewDidLoad() {
      super.viewDidLoad()
      configureSession()
    }

    private func configureSession() {
      guard let device = AVCaptureDevice.default(for: .video),
        let input = try? AVCaptureDeviceInput(device: device),
        session.canAddInput(input)
      else { return }
      session.addInput(input)

      let output = AVCaptureVideoDataOutput()
      output.alwaysDiscardsLateVideoFrames = true
      guard session.canAddOutput(output) else { return }
      session.addOutput(output)
      output.setSampleBufferDelegate(self, queue: .main)

      let layer = AVCaptureVideoPreviewLayer(session: session)
      layer.videoGravity = .resizeAspectFill
      layer.frame = view.bounds
      layer.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
      view.layer?.addSublayer(layer)
      previewLayer = layer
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

    override func viewDidLayout() {
      super.viewDidLayout()
      previewLayer?.frame = view.bounds
    }

    nonisolated func captureOutput(
      _ output: AVCaptureOutput,
      didOutput sampleBuffer: CMSampleBuffer,
      from connection: AVCaptureConnection
    ) {
      guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
      let request = VNDetectBarcodesRequest()
      request.symbologies = [.qr]
      let handler = VNImageRequestHandler(cvPixelBuffer: pixelBuffer, options: [:])
      try? handler.perform([request])
      guard
        let value = (request.results?.first as? VNBarcodeObservation)?.payloadStringValue,
        !value.isEmpty
      else { return }
      MainActor.assumeIsolated { handleScan(value) }
    }

    private func handleScan(_ value: String) {
      guard !didScan else { return }
      didScan = true
      nonisolated(unsafe) let session = self.session
      sessionQueue.async {
        if session.isRunning { session.stopRunning() }
      }
      onScan?(value)
    }
  }
#endif
