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

struct Failure: Error, CustomStringConvertible {
  let description: String
  init(_ description: String) { self.description = description }
}

struct StoreSet: Decodable {
  let canvas: [Int]
  let shots: [String]
}

func captions(in listing: URL) throws -> [String: [String: String]] {
  let locales = try FileManager.default.contentsOfDirectory(
    at: listing, includingPropertiesForKeys: [.isDirectoryKey])
  var found: [String: [String: String]] = [:]
  for locale in locales {
    let file = locale.appendingPathComponent("screenshot_captions.txt")
    guard let text = try? String(contentsOf: file, encoding: .utf8) else { continue }
    var lines: [String: String] = [:]
    for line in text.split(separator: "\n") where !line.trimmingCharacters(in: .whitespaces).isEmpty {
      guard let colon = line.firstIndex(of: ":") else {
        throw Failure("\(file.path) has a line with no \"shot: caption\" form: \(line)")
      }
      lines[String(line[..<colon])] = line[line.index(after: colon)...]
        .trimmingCharacters(in: .whitespaces)
    }
    found[locale.lastPathComponent] = lines
  }
  guard !found.isEmpty else {
    throw Failure("\(listing.path) holds no <locale>/screenshot_captions.txt")
  }
  return found
}

func argument(_ name: String) -> String? {
  let arguments = CommandLine.arguments
  guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else {
    return nil
  }
  return arguments[index + 1]
}

func loadImage(_ url: URL) throws -> CGImage {
  guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
  else {
    throw Failure("\(url.path) is missing or is not an image. Run the capture for its profile first")
  }
  return image
}

func systemBars(in profile: URL) throws -> (top: Int, bottom: Int) {
  let file = profile.appendingPathComponent("system-bars.txt")
  guard let text = try? String(contentsOf: file, encoding: .utf8) else {
    throw Failure("\(file.path) is missing. The capture writes it, so run the capture again")
  }
  let numbers = text.split(whereSeparator: \.isWhitespace).compactMap { Int($0) }
  guard numbers.count == 2 else {
    throw Failure("\(file.path) must hold two numbers, the top and bottom bar heights")
  }
  return (numbers[0], numbers[1])
}

func withoutSystemBars(_ image: CGImage, bars: (top: Int, bottom: Int)) throws -> CGImage {
  let rect = CGRect(
    x: 0, y: bars.top, width: image.width, height: image.height - bars.top - bars.bottom)
  guard let cropped = image.cropping(to: rect) else {
    throw Failure("a \(image.width)x\(image.height) capture could not lose its system bars")
  }
  return cropped
}

func registerDisplayFont(from root: URL) throws -> String {
  let file = root.appendingPathComponent("Whelk/Resources/Fonts/Fraunces72pt-Light.ttf")
  guard FileManager.default.fileExists(atPath: file.path) else {
    throw Failure("the display font is missing at \(file.path). Pass --repo with the checkout")
  }
  var error: Unmanaged<CFError>?
  if !CTFontManagerRegisterFontsForURL(file as CFURL, .process, &error),
    let raised = error?.takeRetainedValue()
  {
    throw Failure("the display font would not register: \(raised)")
  }
  return "Fraunces72pt-Light"
}

func measure(_ text: String, font: CTFont) -> CGFloat {
  let line = CTLineCreateWithAttributedString(
    NSAttributedString(string: text, attributes: [fontKey: font]))
  return CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
}

func wrapped(_ caption: String, font: CTFont, within width: CGFloat) -> [String] {
  var lines: [String] = []
  var current = ""
  for word in caption.split(separator: " ").map(String.init) {
    let candidate = current.isEmpty ? word : current + " " + word
    if measure(candidate, font: font) <= width || current.isEmpty {
      current = candidate
    } else {
      lines.append(current)
      current = word
    }
  }
  if !current.isEmpty { lines.append(current) }
  return lines
}

func drawLines(
  _ lines: [String], font: CTFont, in context: CGContext, left: CGFloat?, width: CGFloat,
  top: CGFloat
) -> CGFloat {
  let leading = CTFontGetSize(font) * 1.28
  for (index, text) in lines.enumerated() {
    let line = CTLineCreateWithAttributedString(
      NSAttributedString(string: text, attributes: [fontKey: font, colorKey: ink]))
    let x = left ?? (width - measure(text, font: font)) / 2
    context.textPosition = CGPoint(x: x, y: top - CGFloat(index + 1) * leading)
    CTLineDraw(line, context)
  }
  return top - CGFloat(lines.count) * leading
}

func plate(_ capture: CGImage, in box: CGRect, context: CGContext) {
  let scale = min(box.width / CGFloat(capture.width), box.height / CGFloat(capture.height))
  let size = CGSize(width: CGFloat(capture.width) * scale, height: CGFloat(capture.height) * scale)
  let rect = CGRect(
    x: box.midX - size.width / 2, y: box.maxY - size.height, width: size.width,
    height: size.height)
  context.interpolationQuality = .high
  context.draw(capture, in: rect)
  context.setStrokeColor(accent)
  context.setLineWidth(2)
  context.stroke(rect.insetBy(dx: -1, dy: -1))
}

func frame(_ capture: CGImage, caption: String, fontName: String, width: Int, height: Int) throws
  -> CGImage
{
  guard
    let context = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
  else {
    throw Failure("a \(width)x\(height) bitmap could not be allocated")
  }
  let canvas = CGSize(width: width, height: height)
  context.setFillColor(ground)
  context.fill(CGRect(origin: .zero, size: canvas))

  if canvas.width > canvas.height {
    let margin = canvas.height * 0.08
    let column = canvas.width * 0.30
    let font = CTFontCreateWithName(fontName as CFString, canvas.height * 0.062, nil)
    let lines = wrapped(caption, font: font, within: column - margin)
    let leading = CTFontGetSize(font) * 1.28
    let top = canvas.height / 2 + CGFloat(lines.count) * leading / 2
    let bottom = drawLines(lines, font: font, in: context, left: margin, width: column, top: top)
    context.setFillColor(accent)
    context.fill(CGRect(x: margin, y: bottom - leading * 0.5, width: column * 0.35, height: 2))
    let box = CGRect(
      x: column + margin * 0.5, y: margin, width: canvas.width - column - margin * 1.5,
      height: canvas.height - margin * 2)
    plate(capture, in: box, context: context)
  } else {
    let margin = canvas.width * 0.085
    let font = CTFontCreateWithName(fontName as CFString, canvas.width * 0.062, nil)
    let lines = wrapped(caption, font: font, within: canvas.width - margin * 2)
    let bottom = drawLines(
      lines, font: font, in: context, left: nil, width: canvas.width,
      top: canvas.height - canvas.height * 0.045)
    let rule = canvas.width * 0.14
    let ruleY = bottom - canvas.height * 0.018
    context.setFillColor(accent)
    context.fill(CGRect(x: (canvas.width - rule) / 2, y: ruleY, width: rule, height: 2))
    let box = CGRect(
      x: margin, y: margin * 0.6, width: canvas.width - margin * 2,
      height: ruleY - canvas.height * 0.03 - margin * 0.6)
    plate(capture, in: box, context: context)
  }

  guard let framed = context.makeImage() else {
    throw Failure("the framed \(width)x\(height) image could not be rendered")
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
  guard let raw = argument("--raw"), let out = argument("--out") else {
    throw Failure(
      "usage: swift scripts/frame-play-screenshots.swift --raw <dir> --out <dir> "
        + "[--repo <checkout>] [--sets a,b]. The raw dir holds one folder for each "
        + "capture profile")
  }
  let root = URL(fileURLWithPath: argument("--repo") ?? FileManager.default.currentDirectoryPath)
  let listing = root.appendingPathComponent("store/google-play")
  let rawDirectory = URL(fileURLWithPath: raw)
  let outDirectory = URL(fileURLWithPath: out)
  let sets = try JSONDecoder().decode(
    [String: StoreSet].self,
    from: Data(contentsOf: listing.appendingPathComponent("screenshot_sets.json")))
  let wanted = argument("--sets").map { Set($0.split(separator: ",").map(String.init)) }
  let fontName = try registerDisplayFont(from: root)

  for (locale, lines) in try captions(in: listing).sorted(by: { $0.key < $1.key }) {
    for (name, set) in sets.sorted(by: { $0.key < $1.key }) {
      if let wanted, !wanted.contains(name) { continue }
      guard set.canvas.count == 2 else {
        throw Failure("the \(name) set needs a canvas of two numbers, width and height")
      }
      let directory = outDirectory.appendingPathComponent("\(locale)/\(name)")
      try? FileManager.default.removeItem(at: directory)
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
      for (index, shot) in set.shots.enumerated() {
        let parts = shot.split(separator: "/").map(String.init)
        guard parts.count == 2, let caption = lines[parts[1]] else {
          throw Failure("\(shot) in the \(name) set has no \(locale) caption")
        }
        let profile = rawDirectory.appendingPathComponent(parts[0])
        let capture = try withoutSystemBars(
          loadImage(profile.appendingPathComponent("\(parts[1]).png")),
          bars: systemBars(in: profile))
        let framed = try frame(
          capture, caption: caption, fontName: fontName, width: set.canvas[0],
          height: set.canvas[1])
        let target = directory.appendingPathComponent(
          String(format: "%02d-%@.png", index + 1, parts[1]))
        try write(framed, to: target)
        print("\(locale)/\(name)/\(target.lastPathComponent)  \(framed.width)x\(framed.height)  \(caption)")
      }
    }
  }
}

do {
  try run()
} catch {
  FileHandle.standardError.write(Data("\(error)\n".utf8))
  exit(1)
}
