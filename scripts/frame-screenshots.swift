#!/usr/bin/env swift
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

let ground = CGColor(red: 0xFB / 255, green: 0xF7 / 255, blue: 0xF0 / 255, alpha: 1)
let ink = CGColor(red: 0x1A / 255, green: 0x1B / 255, blue: 0x1E / 255, alpha: 1)
let accent = CGColor(red: 0x17 / 255, green: 0x72 / 255, blue: 0x6B / 255, alpha: 1)

let fontKey = NSAttributedString.Key(kCTFontAttributeName as String)
let colorKey = NSAttributedString.Key(kCTForegroundColorAttributeName as String)

struct StoreSize {
  let width: Int
  let height: Int
  let name: String
  let exact: Bool
}

let storeSizes = [
  StoreSize(width: 1206, height: 2622, name: "the iPhone with Dynamic Island", exact: true),
  StoreSize(width: 1398, height: 2034, name: "the iPhone Duo outer display", exact: true),
  StoreSize(width: 2007, height: 2853, name: "the iPhone Duo inner display", exact: true),
  StoreSize(width: 2064, height: 2752, name: "the 13 inch iPad", exact: true),
  StoreSize(width: 2880, height: 1800, name: "the Mac", exact: false),
]

func canvasFor(width: Int, height: Int, forced: StoreSize?) -> StoreSize? {
  if let exact = storeSizes.first(where: { $0.exact && $0.width == width && $0.height == height }) {
    return exact
  }
  if let forced { return forced }
  guard width > height else { return nil }
  return storeSizes.first(where: { !$0.exact && $0.width > $0.height })
}

struct Failure: Error, CustomStringConvertible {
  let description: String
  init(_ description: String) { self.description = description }
}

func argument(_ name: String) -> String? {
  let arguments = CommandLine.arguments
  guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else {
    return nil
  }
  return arguments[index + 1]
}

func exportedAttachments(in manifest: URL) throws -> [(file: String, name: String)] {
  let data = try Data(contentsOf: manifest)
  let parsed = try JSONSerialization.jsonObject(with: data)
  var found: [(String, String)] = []

  func walk(_ node: Any) {
    if let list = node as? [Any] {
      list.forEach(walk)
      return
    }
    guard let object = node as? [String: Any] else { return }
    let named =
      object["suggestedHumanReadableName"] as? String ?? object["name"] as? String
    if let file = object["exportedFileName"] as? String, let named {
      found.append((file, named))
    }
    object.values.forEach(walk)
  }

  walk(parsed)
  return found.map { (file: $0.0, name: $0.1) }
}

func loadCaptions(from root: URL, locale: String) throws -> [String: String] {
  let file = root.appendingPathComponent("store/app-store/\(locale)/screenshot_captions.txt")
  guard let text = try? String(contentsOf: file, encoding: .utf8) else {
    throw Failure(
      "\(file.path) is missing. Write one `<capture>: <caption>` line for each "
        + "capture, or pass --locale with a language the store folder holds")
  }
  var captions: [String: String] = [:]
  for line in text.split(separator: "\n") where !line.trimmingCharacters(in: .whitespaces).isEmpty {
    guard let colon = line.firstIndex(of: ":") else {
      throw Failure("\(file.lastPathComponent) has a line with no colon: \(line)")
    }
    let stem = line[..<colon].trimmingCharacters(in: .whitespaces)
    captions[stem] = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
  }
  return captions
}

func capturedImages(in directory: URL) throws -> [(file: String, name: String)] {
  let manifest = directory.appendingPathComponent("manifest.json")
  if FileManager.default.fileExists(atPath: manifest.path) {
    return try exportedAttachments(in: manifest)
  }
  let files = try FileManager.default.contentsOfDirectory(atPath: directory.path)
    .filter { $0.hasSuffix(".png") }
    .sorted()
  guard !files.isEmpty else {
    throw Failure(
      "\(directory.path) holds no PNG and no manifest.json. Point --shots at the "
        + "WHELK_CAPTURE_DIR of a capture run, or at an xcresulttool export")
  }
  return files.map { (file: $0, name: $0) }
}

func loadImage(_ url: URL) throws -> CGImage {
  guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
  else {
    throw Failure("\(url.lastPathComponent) is not an image this can read")
  }
  return image
}

func registerDisplayFont(from root: URL) throws -> String {
  let file = root.appendingPathComponent("Whelk/Resources/Fonts/Fraunces72pt-Light.ttf")
  guard FileManager.default.fileExists(atPath: file.path) else {
    throw Failure(
      "the display font is missing at \(file.path). Run this from a checkout, "
        + "and pass --repo if the working directory is elsewhere")
  }
  var error: Unmanaged<CFError>?
  if !CTFontManagerRegisterFontsForURL(file as CFURL, .process, &error),
    let raised = error?.takeRetainedValue()
  {
    throw Failure("the display font would not register: \(raised)")
  }
  return "Fraunces72pt-Light"
}

func wrapped(_ caption: String, font: CTFont, within width: CGFloat) -> [String] {
  func measure(_ text: String) -> CGFloat {
    let line = CTLineCreateWithAttributedString(
      NSAttributedString(string: text, attributes: [fontKey: font]))
    return CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
  }

  if measure(caption) <= width { return [caption] }

  let words = caption.split(separator: " ").map(String.init)
  var lines: [String] = []
  var current = ""
  for word in words {
    let candidate = current.isEmpty ? word : current + " " + word
    if measure(candidate) <= width || current.isEmpty {
      current = candidate
    } else {
      lines.append(current)
      current = word
    }
  }
  if !current.isEmpty { lines.append(current) }
  return lines
}

func draw(_ lines: [String], font: CTFont, in context: CGContext, canvas: CGSize, top: CGFloat) {
  let leading = CTFontGetSize(font) * 1.28
  for (index, text) in lines.enumerated() {
    let line = CTLineCreateWithAttributedString(
      NSAttributedString(string: text, attributes: [fontKey: font, colorKey: ink]))
    let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
    context.textPosition = CGPoint(
      x: (canvas.width - width) / 2, y: top - CGFloat(index + 1) * leading)
    CTLineDraw(line, context)
  }
}

func frame(_ capture: CGImage, caption: String, fontName: String, forced: StoreSize?) throws
  -> CGImage
{
  let width = capture.width
  let height = capture.height
  guard let size = canvasFor(width: width, height: height, forced: forced) else {
    let known = storeSizes.filter { $0.exact }.map { "\($0.width)x\($0.height) for \($0.name)" }
      .joined(separator: ", ")
    throw Failure(
      "the capture is \(width)x\(height), which no store slot takes. A portrait "
        + "capture must be exactly one of \(known). A landscape capture is scaled "
        + "into the Mac canvas, so this one is neither. Pass --canvas mac to "
        + "frame it onto the Mac canvas whatever its shape")
  }

  let canvas = CGSize(width: CGFloat(size.width), height: CGFloat(size.height))
  guard
    let context = CGContext(
      data: nil, width: size.width, height: size.height, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else {
    throw Failure("a \(width)x\(height) bitmap could not be allocated")
  }

  context.setFillColor(ground)
  context.fill(CGRect(origin: .zero, size: canvas))

  let font = CTFontCreateWithName(fontName as CFString, canvas.width * 0.049, nil)
  let margin = canvas.width * 0.085
  let lines = wrapped(caption, font: font, within: canvas.width - margin * 2)
  draw(lines, font: font, in: context, canvas: canvas, top: canvas.height - canvas.height * 0.052)

  let ruleWidth = canvas.width * 0.14
  let ruleY =
    canvas.height - canvas.height * 0.052 - CGFloat(lines.count) * (CTFontGetSize(font) * 1.28)
    - canvas.height * 0.022
  context.setFillColor(accent)
  context.fill(
    CGRect(x: (canvas.width - ruleWidth) / 2, y: ruleY, width: ruleWidth, height: 2))

  let plateTop = ruleY - canvas.height * 0.038
  let availableWidth = canvas.width - margin * 2
  let availableHeight = plateTop - margin
  let scale = min(
    availableWidth / CGFloat(width), availableHeight / CGFloat(height))
  let plateWidth = CGFloat(width) * scale
  let plateHeight = CGFloat(height) * scale
  let plate = CGRect(
    x: (canvas.width - plateWidth) / 2, y: plateTop - plateHeight,
    width: plateWidth, height: plateHeight)

  context.draw(capture, in: plate)
  context.setStrokeColor(accent)
  context.setLineWidth(2)
  context.stroke(plate.insetBy(dx: -1, dy: -1))

  guard let framed = context.makeImage() else {
    throw Failure("the framed \(size.name) image could not be rendered")
  }
  return framed
}

func write(_ image: CGImage, to url: URL) throws {
  guard
    let destination = CGImageDestinationCreateWithURL(
      url as CFURL, UTType.png.identifier as CFString, 1, nil)
  else {
    throw Failure("\(url.path) could not be opened for writing")
  }
  CGImageDestinationAddImage(destination, image, nil)
  guard CGImageDestinationFinalize(destination) else {
    throw Failure("\(url.path) could not be written")
  }
}

func run() throws {
  guard let shots = argument("--shots"), let out = argument("--out") else {
    throw Failure(
      "usage: swift scripts/frame-screenshots.swift --shots <dir> --out <dir> "
        + "[--display <n>] [--canvas mac] [--locale <tag>] [--repo <checkout>]. The shots dir is a "
        + "WHELK_CAPTURE_DIR, or what `xcrun xcresulttool export attachments` wrote")
  }
  let root = URL(fileURLWithPath: argument("--repo") ?? FileManager.default.currentDirectoryPath)
  let shotsDirectory = URL(fileURLWithPath: shots)
  let outDirectory = URL(fileURLWithPath: out)

  let captions = try loadCaptions(from: root, locale: argument("--locale") ?? "en-US")
  let attachments = try capturedImages(in: shotsDirectory)
  let suffix = argument("--display").map { "-display\($0)" } ?? ""

  var forced: StoreSize?
  if let named = argument("--canvas") {
    guard named == "mac" else {
      throw Failure("--canvas takes mac, and nothing else. It was given \(named)")
    }
    forced = storeSizes.first { !$0.exact }
  }

  let fontName = try registerDisplayFont(from: root)
  try FileManager.default.createDirectory(
    at: outDirectory, withIntermediateDirectories: true)

  var written = 0
  var skipped: [String] = []
  for attachment in attachments {
    let exported = (attachment.name as NSString).deletingPathExtension
    guard
      let stem = captions.keys.first(where: {
        exported == $0 + suffix || exported.hasPrefix($0 + suffix + "_")
      }),
      let caption = captions[stem]
    else {
      skipped.append(attachment.name)
      continue
    }
    let capture = try loadImage(shotsDirectory.appendingPathComponent(attachment.file))
    let framed = try frame(capture, caption: caption, fontName: fontName, forced: forced)
    let target = outDirectory.appendingPathComponent("\(stem).png")
    try write(framed, to: target)
    print("\(stem).png  \(framed.width)x\(framed.height)  \(caption)")
    written += 1
  }

  if written == 0 {
    throw Failure(
      "no capture in \(shots) has a caption. It holds: "
        + (skipped.isEmpty ? "nothing" : skipped.joined(separator: ", ")))
  }
  let missing = captions.keys.sorted().filter {
    !FileManager.default.fileExists(atPath: outDirectory.appendingPathComponent("\($0).png").path)
  }
  if !missing.isEmpty {
    print("no capture reached: \(missing.joined(separator: ", "))")
  }
  print("framed \(written) of \(captions.count) into \(outDirectory.path)")
}

do {
  try run()
} catch {
  FileHandle.standardError.write(Data("\(error)\n".utf8))
  exit(1)
}
