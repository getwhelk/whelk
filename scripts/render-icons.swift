#!/usr/bin/env swift
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

let paper = CGColor(red: 0xFB / 255, green: 0xF7 / 255, blue: 0xF0 / 255, alpha: 1)
let ink = CGColor(red: 0x1A / 255, green: 0x1B / 255, blue: 0x1E / 255, alpha: 1)
let inkFrame = CGColor(red: 0x1A / 255, green: 0x1B / 255, blue: 0x1E / 255, alpha: 0.55)
let secondary = CGColor(red: 0x5F / 255, green: 0x5D / 255, blue: 0x59 / 255, alpha: 1)
let hairline = CGColor(red: 0xE0 / 255, green: 0xDD / 255, blue: 0xD6 / 255, alpha: 1)

let fullTurns: [CGFloat] = [0, 6, -3.6, 11.76, -12.82, 26.5, -36.42]
let mediumTurns = Array(fullTurns[2...])
let innerTurns = Array(fullTurns[4...])

enum Form {
  case full
  case medium
  case reduced
}

enum Plate {
  case rounded
  case square
  case bleed
}

let markOrigin = CGPoint(x: 55.7, y: 43.21)
let markScale: CGFloat = 1.05
let viewBox: CGFloat = 100
let plateCornerRatio: CGFloat = 0.2237

func appendHalfTurn(
  to path: CGMutablePath, from x0: CGFloat, to x1: CGFloat, mapping: (CGPoint) -> CGPoint
) {
  let center = (x0 + x1) / 2
  let radius = abs(x1 - x0) / 2
  let start: CGFloat = x0 > center ? 0 : .pi
  let steps = 180
  for step in 0...steps {
    let theta = start + .pi * CGFloat(step) / CGFloat(steps)
    let point = CGPoint(x: center + radius * cos(theta), y: radius * sin(theta))
    let mapped = mapping(point)
    if path.isEmpty, step == 0 {
      path.move(to: mapped)
    } else {
      path.addLine(to: mapped)
    }
  }
}

func spiralPath(turns: [CGFloat], mapping: (CGPoint) -> CGPoint) -> CGPath {
  let path = CGMutablePath()
  for index in 0..<(turns.count - 1) {
    appendHalfTurn(to: path, from: turns[index], to: turns[index + 1], mapping: mapping)
  }
  return path
}

func render(size: Int, form: Form, plate plateShape: Plate, to url: URL) throws {
  let side = CGFloat(size)
  let alpha: CGImageAlphaInfo = plateShape == .square ? .noneSkipLast : .premultipliedLast
  guard
    let context = CGContext(
      data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: alpha.rawValue
    )
  else { throw Failure("could not create a \(size)x\(size) context") }

  context.setAllowsAntialiasing(true)
  context.setShouldAntialias(true)

  let unit = side / viewBox

  func fromViewBox(_ point: CGPoint) -> CGPoint {
    CGPoint(x: point.x * unit, y: side - point.y * unit)
  }
  func fromMark(_ point: CGPoint) -> CGPoint {
    fromViewBox(
      CGPoint(
        x: markOrigin.x + markScale * point.x,
        y: markOrigin.y + markScale * point.y
      ))
  }

  let bounds = CGRect(x: 0, y: 0, width: side, height: side)
  let plate =
    plateShape == .rounded
    ? CGPath(
      roundedRect: bounds,
      cornerWidth: side * plateCornerRatio, cornerHeight: side * plateCornerRatio,
      transform: nil)
    : CGPath(rect: bounds, transform: nil)
  context.addPath(plate)
  context.setFillColor(paper)
  context.fillPath()

  context.setLineCap(.round)
  context.setLineJoin(.round)

  if case .full = form, plateShape != .bleed {
    let inset = 6 * unit
    let frame = CGPath(
      roundedRect: CGRect(x: inset, y: inset, width: side - 2 * inset, height: side - 2 * inset),
      cornerWidth: 17.5 * unit, cornerHeight: 17.5 * unit, transform: nil
    )
    context.addPath(frame)
    context.setStrokeColor(inkFrame)
    context.setLineWidth(0.7 * unit)
    context.strokePath()
  }

  let strokeUnit = unit * markScale
  switch form {
  case .full:
    context.addPath(spiralPath(turns: fullTurns, mapping: fromMark))
    context.setStrokeColor(ink)
    context.setLineWidth(1.6 * strokeUnit)
    context.strokePath()

    context.addPath(spiralPath(turns: innerTurns, mapping: fromMark))
    context.setStrokeColor(ink)
    context.setLineWidth(3 * strokeUnit)
    context.strokePath()
  case .medium:
    context.addPath(spiralPath(turns: mediumTurns, mapping: fromMark))
    context.setStrokeColor(ink)
    context.setLineWidth(3 * strokeUnit)
    context.strokePath()

    context.addPath(spiralPath(turns: innerTurns, mapping: fromMark))
    context.setStrokeColor(ink)
    context.setLineWidth(4.6 * strokeUnit)
    context.strokePath()
  case .reduced:
    context.addPath(spiralPath(turns: innerTurns, mapping: fromMark))
    context.setStrokeColor(ink)
    context.setLineWidth(6 * strokeUnit)
    context.strokePath()
  }

  try writePNG(context, to: url)
}

func writePNG(_ context: CGContext, to url: URL) throws {
  guard let image = context.makeImage(),
    let destination = CGImageDestinationCreateWithURL(
      url as CFURL, UTType.png.identifier as CFString, 1, nil)
  else { throw Failure("could not encode \(url.lastPathComponent)") }
  CGImageDestinationAddImage(destination, image, nil)
  guard CGImageDestinationFinalize(destination) else {
    throw Failure("could not write \(url.lastPathComponent)")
  }
}

func registeredFont(_ file: String, name: String, size: CGFloat, root: URL) throws -> CTFont {
  let url = root.appendingPathComponent("Whelk/Resources/Fonts/\(file)")
  var error: Unmanaged<CFError>?
  if !CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error),
    let raised = error?.takeRetainedValue(),
    CFErrorGetCode(raised) != CTFontManagerError.alreadyRegistered.rawValue
  {
    throw Failure("\(file) would not register: \(raised)")
  }
  return CTFontCreateWithName(name as CFString, size, nil)
}

func draw(
  _ text: String, font: CTFont, color: CGColor, kern: CGFloat = 0, at point: CGPoint,
  in context: CGContext
) {
  let attributes: [NSAttributedString.Key: Any] = [
    NSAttributedString.Key(kCTFontAttributeName as String): font,
    NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
    NSAttributedString.Key(kCTKernAttributeName as String): kern,
  ]
  let line = CTLineCreateWithAttributedString(
    NSAttributedString(string: text, attributes: attributes))
  context.textPosition = point
  CTLineDraw(line, context)
}

func renderShareImage(to url: URL, root: URL) throws {
  let width = 1200
  let height = 630
  guard
    let context = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
    )
  else { throw Failure("could not create the share image context") }
  context.setAllowsAntialiasing(true)
  context.setShouldAntialias(true)
  context.setFillColor(paper)
  context.fill(CGRect(x: 0, y: 0, width: width, height: height))

  let side: CGFloat = 470
  let origin = CGPoint(x: 60, y: (CGFloat(height) - side) / 2)
  let unit = side / viewBox
  func fromMark(_ point: CGPoint) -> CGPoint {
    CGPoint(
      x: origin.x + (markOrigin.x + markScale * point.x) * unit,
      y: origin.y + side - (markOrigin.y + markScale * point.y) * unit)
  }
  context.setLineCap(.round)
  context.setLineJoin(.round)
  context.addPath(spiralPath(turns: fullTurns, mapping: fromMark))
  context.setStrokeColor(ink)
  context.setLineWidth(1.6 * unit * markScale)
  context.strokePath()
  context.addPath(spiralPath(turns: innerTurns, mapping: fromMark))
  context.setLineWidth(3 * unit * markScale)
  context.strokePath()

  let display = try registeredFont(
    "Fraunces72pt-Light.ttf", name: "Fraunces72pt-Light", size: 62, root: root)
  let label = CTFontCreateUIFontForLanguage(.userFixedPitch, 20, nil)!
  draw("An agent that", font: display, color: ink, at: CGPoint(x: 600, y: 340), in: context)
  draw("answers to you.", font: display, color: ink, at: CGPoint(x: 600, y: 268), in: context)
  context.setFillColor(hairline)
  context.fill(CGRect(x: 600, y: 238, width: 530, height: 1.5))
  draw(
    "PRIVATE BY WHELK \u{00B7} GETWHELK.COM", font: label, color: secondary, kern: 2.8,
    at: CGPoint(x: 600, y: 200), in: context)

  try writePNG(context, to: url)
}

struct Failure: Error, CustomStringConvertible {
  let description: String
  init(_ description: String) { self.description = description }
}

let outputs: [(path: String, size: Int, form: Form, plate: Plate)] = [
  ("Whelk/Assets.xcassets/LogoTile.imageset/logo-tile.png", 512, .full, .square),
  ("site/favicon-64.png", 64, .medium, .rounded),
  ("site/apple-touch-icon.png", 180, .full, .square),
  ("site/logo-512.png", 512, .full, .rounded),
  ("brand/google/oauth-consent-120.png", 120, .full, .rounded),
  ("brand/google/marketplace-icon-128.png", 128, .full, .rounded),
  ("brand/google/marketplace-icon-32.png", 32, .reduced, .rounded),
  ("linux/packaging/icons/48/app.whelk.Whelk.png", 48, .reduced, .rounded),
  ("linux/packaging/icons/64/app.whelk.Whelk.png", 64, .medium, .rounded),
  ("linux/packaging/icons/128/app.whelk.Whelk.png", 128, .full, .rounded),
  ("linux/packaging/icons/256/app.whelk.Whelk.png", 256, .full, .rounded),
  ("linux/packaging/icons/512/app.whelk.Whelk.png", 512, .full, .rounded),
  ("brand/store/play-icon-512.png", 512, .full, .bleed),
]

let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
do {
  for output in outputs {
    let url = root.appendingPathComponent(output.path)
    try render(size: output.size, form: output.form, plate: output.plate, to: url)
    print("wrote \(output.path) (\(output.size)px, \(output.form), \(output.plate))")
  }
  try renderShareImage(to: root.appendingPathComponent("site/og.png"), root: root)
  print("wrote site/og.png (1200x630)")
} catch {
  FileHandle.standardError.write("render-icons: \(error)\n".data(using: .utf8)!)
  exit(1)
}
