import ImageIO
import SwiftUI
import UniformTypeIdentifiers
import WhelkKit

#if canImport(UIKit)
  import UIKit
#elseif canImport(AppKit)
  import AppKit
#endif

func imageAttachmentForUpload(data: Data, mimeType: String, filename: String?) -> MessageAttachment
{
  let lower = mimeType.lowercased()
  guard lower == "image/heic" || lower == "image/heif", let jpeg = jpegEncoded(data) else {
    return MessageAttachment(kind: .image, mimeType: mimeType, filename: filename, data: data)
  }
  let name = (filename as NSString?)?.deletingPathExtension.appending(".jpg") ?? "image.jpg"
  return MessageAttachment(kind: .image, mimeType: "image/jpeg", filename: name, data: jpeg)
}

private func jpegEncoded(_ data: Data) -> Data? {
  #if canImport(UIKit)
    return UIImage(data: data)?.jpegData(compressionQuality: 0.9)
  #elseif canImport(AppKit)
    guard let image = NSImage(data: data), let tiff = image.tiffRepresentation,
      let rep = NSBitmapImageRep(data: tiff)
    else { return nil }
    return rep.representation(using: .jpeg, properties: [.compressionFactor: 0.9])
  #else
    return nil
  #endif
}

func decodedImage(_ data: Data) -> Image? {
  guard !data.isEmpty else { return nil }
  #if canImport(UIKit)
    return UIImage(data: data).map(Image.init(uiImage:))
  #elseif canImport(AppKit)
    return NSImage(data: data).map(Image.init(nsImage:))
  #else
    return nil
  #endif
}

func attachmentThumbnail(_ data: Data, maxPixels: Int) -> Image? {
  guard !data.isEmpty,
    let source = CGImageSourceCreateWithData(data as CFData, nil),
    let thumbnail = CGImageSourceCreateThumbnailAtIndex(
      source, 0,
      [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: maxPixels,
      ] as CFDictionary)
  else { return nil }
  #if canImport(UIKit)
    return Image(uiImage: UIImage(cgImage: thumbnail))
  #elseif canImport(AppKit)
    return Image(nsImage: NSImage(cgImage: thumbnail, size: .zero))
  #else
    return nil
  #endif
}

struct AttachmentThumbnail: View {
  let attachment: MessageAttachment
  var size: CGFloat = 56

  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var thumbnail: Image?

  var body: some View {
    Group {
      if let thumbnail {
        thumbnail
          .resizable()
          .scaledToFill()
      } else {
        VStack(spacing: 2) {
          Image(systemName: "doc")
            .accessibilityHidden(true)
          if let name = attachment.filename {
            Text(name).font(WhelkFont.ui(8)).lineLimit(1)
          }
        }
        .foregroundStyle(WhelkColor.secondary)
        .padding(4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(attachment.filename ?? "Attachment")
      }
    }
    .frame(width: size, height: size)
    .clipShape(RoundedRectangle(cornerRadius: 4))
    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(WhelkColor.hairlineEmphasis))
    .task(id: attachment.id) {
      let bytes =
        attachment.data.isEmpty
        ? (try? appEnvironment.attachments.bytes(of: attachment.id)) ?? Data()
        : attachment.data
      thumbnail = attachmentThumbnail(bytes, maxPixels: Int(size * 3))
    }
  }
}

struct AttachmentViewer: View {
  let attachment: MessageAttachment
  @Environment(\.dismiss) private var dismiss
  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var shareURL: URL?
  @State private var bytes = Data()

  var body: some View {
    NavigationStack {
      ScrollView([.horizontal, .vertical]) {
        if let image = decodedImage(bytes) {
          image.resizable().scaledToFit()
        } else {
          ContentUnavailableView("Can't preview this file", systemImage: "doc")
        }
      }
      .navigationTitle(attachment.filename ?? "Attachment")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          if let shareURL {
            ShareLink(item: shareURL) { Image(systemName: "square.and.arrow.up") }
              .accessibilityLabel("Share")
          }
        }
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { dismiss() }
        }
      }
      .task(id: attachment.id) {
        bytes =
          attachment.data.isEmpty
          ? (try? appEnvironment.attachments.bytes(of: attachment.id)) ?? Data()
          : attachment.data
        if shareURL == nil { shareURL = exportedFileURL() }
      }
      .onDisappear {
        if let shareURL { try? FileManager.default.removeItem(at: shareURL) }
      }
    }
  }

  private func exportedFileURL() -> URL? {
    let ext = UTType(mimeType: attachment.mimeType)?.preferredFilenameExtension
    let name = attachment.filename ?? "attachment-\(attachment.id)" + (ext.map { ".\($0)" } ?? "")
    let url = FileManager.default.temporaryDirectory.appending(path: name)
    do {
      try bytes.write(to: url, options: .atomic)
      return url
    } catch {
      return nil
    }
  }
}
