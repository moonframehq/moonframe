import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

// Draws the background of an app's disk image window: a pennant in a colour
// its icon stands out on, striped like Moonframe's moon, pointing from the
// app (left) to the Applications shortcut (right). Finder draws the two
// icons and their names on top, at the positions in
// assets/macos/dmg/settings.py. scripts/release/make-dmg.sh runs this for
// each image it builds:
//
//   swift scripts/draw-dmg-background.swift APP_NAME ICON OUT_DIR
//
// The words stay above the 56 points a path bar and status bar take, for
// people who show them everywhere. The window shows 420 points; the rest is
// bleed, for title bars of other heights.
//
// The release's runners have an older Swift than a developer's Mac may: long
// expressions there need their types stated, and Double and CGFloat kept apart.
let width = 660.0, height = 460.0
let app = CGPoint(x: 170, y: 212)
let space = CGColorSpace(name: CGColorSpace.sRGB)!

guard CommandLine.arguments.count == 4 else {
    FileHandle.standardError.write(Data("usage: draw-dmg-background.swift APP_NAME ICON OUT_DIR\n".utf8))
    exit(2)
}
let name = CommandLine.arguments[1]
let icon = URL(fileURLWithPath: CommandLine.arguments[2])
let out = URL(fileURLWithPath: CommandLine.arguments[3])

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
}
let cream: UInt32 = 0xf6eedc
let stripes: [UInt32] = [0xf2b33d, 0xe8642c, 0xc53d23]

// Panels, the preferred first. Cream words read on all of them.
let teal: UInt32 = 0x2e6462, sky: UInt32 = 0x3a84ad, cobalt: UInt32 = 0x3f6fd0, brown: UInt32 = 0x3b2417
let panels = [teal, sky, cobalt, brown]
// Apps whose panel was chosen by eye; any other gets one from its icon.
let chosen = [
    // keep-sorted start
    "Cabinet": cobalt,
    "Simple": sky,
    // keep-sorted end
]

/// CIE L*a*b* (D65), where distance is roughly how different colours look.
func lab(_ rgb: [Double]) -> [Double] {
    let c = rgb.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
    let xyz = [(0.4124 * c[0] + 0.3576 * c[1] + 0.1805 * c[2]) / 0.9505,
               0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2],
               (0.0193 * c[0] + 0.1192 * c[1] + 0.9505 * c[2]) / 1.089]
    let f = xyz.map { $0 > 0.008856 ? cbrt($0) : 7.787 * $0 + 16 / 116 }
    return [116 * f[1] - 16, 500 * (f[0] - f[1]), 200 * (f[1] - f[2])]
}

/// The colours just inside the icon's left, right, top and bottom edges.
func edges(of url: URL) -> [[Double]] {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return [] }
    let images = (0..<CGImageSourceGetCount(source)).compactMap { CGImageSourceCreateImageAtIndex(source, $0, nil) }
    guard let image = images.max(by: { $0.width < $1.width }) else { return [] }
    let size = 256
    var pixels = [UInt8](repeating: 0, count: size * size * 4)
    let cx = CGContext(data: &pixels, width: size, height: size, bitsPerComponent: 8, bytesPerRow: size * 4,
                       space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    cx.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
    let last = size - 1, middle = size / 2
    let rays: [(Int) -> (Int, Int)] = [{ ($0, middle) }, { (last - $0, middle) }, { (middle, $0) }, { (middle, last - $0) }]
    return rays.compactMap { ray in
        // Six pixels in from the first opaque one, past any light rim.
        guard let first = (0..<middle).first(where: { let (x, y) = ray($0); return pixels[(y * size + x) * 4 + 3] > 250 })
        else { return nil }
        let (x, y) = ray(min(first + 6, middle))
        return (0..<3).map { Double(pixels[(y * size + x) * 4 + $0]) / 255 }
    }
}

func distance(_ a: [Double], _ b: [Double]) -> Double {
    var sum = 0.0
    for (a, b) in zip(a, b) { sum += (a - b) * (a - b) }
    return sum.squareRoot()
}

/// The first panel the icon's whole edge stands out on, or the one it
/// stands out on most.
func panel() -> UInt32 {
    if let panel = chosen[name] { return panel }
    let edge = edges(of: icon).map(lab)
    guard !edge.isEmpty else { return teal }
    let contrast: [Double] = panels.map { (hex: UInt32) -> Double in
        let panel = lab([hex >> 16, hex >> 8, hex].map { (part: UInt32) -> Double in Double(part & 0xff) / 255 })
        return edge.map { distance($0, panel) }.min()!
    }
    if let first = contrast.firstIndex(where: { $0 >= 25 }) { return panels[first] }
    return panels[contrast.firstIndex(of: contrast.max()!)!]
}

func line(_ string: String, _ font: CTFont, _ color: CGColor) -> CTLine {
    CTLineCreateWithAttributedString(NSAttributedString(string: string, attributes: [
        kCTFontAttributeName as NSAttributedString.Key: font,
        kCTForegroundColorAttributeName as NSAttributedString.Key: color,
    ]))
}
func measure(_ line: CTLine) -> Double { CTLineGetTypographicBounds(line, nil, nil, nil) }

func draw(scale: CGFloat, panel: UInt32) -> CGImage {
    let cx = CGContext(data: nil, width: Int(width * scale), height: Int(height * scale), bitsPerComponent: 8,
                       bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
    cx.scaleBy(x: scale, y: scale)
    // Points from the top left, as Finder places icons.
    cx.translateBy(x: 0, y: height)
    cx.scaleBy(x: 1, y: -1)
    cx.setFillColor(color(cream))
    cx.fill(CGRect(x: 0, y: 0, width: width, height: height))

    // The pennant: the widest stripe first, each narrower one over it, with
    // a cream line between them.
    func pennant(_ offset: Double, _ fill: UInt32) {
        let slope = 104 / app.y
        let path = CGMutablePath()
        path.move(to: CGPoint(x: -4, y: 0))
        path.addLine(to: CGPoint(x: 290 + offset, y: 0))
        path.addLine(to: CGPoint(x: 394 + offset, y: app.y))
        path.addLine(to: CGPoint(x: 394 + offset - slope * (height - app.y), y: height))
        path.addLine(to: CGPoint(x: -4, y: height))
        path.closeSubpath()
        cx.addPath(path)
        cx.setFillColor(color(fill))
        cx.fillPath()
    }
    for (index, stripe) in stripes.enumerated().reversed() {
        let offset = Double(index + 1) * 18
        pennant(offset, stripe)
        pennant(offset - 16, cream)
    }
    pennant(0, panel)

    func text(_ line: CTLine, x: Double, y: Double) {
        cx.saveGState()
        // CoreText draws bottom-up: flip back around the baseline.
        cx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        cx.textPosition = CGPoint(x: x, y: y)
        CTLineDraw(line, cx)
        cx.restoreGState()
    }
    func title(_ size: Double) -> CTLine {
        line(name, CTFontCreateWithName("Georgia-Bold" as CFString, size, nil), color(cream))
    }
    let fit = min(1, 240 / measure(title(38)))
    text(title(38 * fit), x: 40, y: 66)
    text(line("Drag it into Applications", CTFontCreateUIFontForLanguage(.system, 14, nil)!, color(cream, 0.9)),
         x: 41, y: 92)

    // Finder writes the app's name in black: a cream pill under it.
    let label = CGFloat(measure(line("\(name).app", CTFontCreateUIFontForLanguage(.system, 13, nil)!, color(0))))
    let pill = CGRect(x: app.x - label / 2 - 12, y: app.y + 71, width: label + 24, height: 22)
    cx.addPath(CGPath(roundedRect: pill, cornerWidth: 11, cornerHeight: 11, transform: nil))
    cx.setFillColor(color(cream))
    cx.fillPath()
    return cx.makeImage()!
}

let background = panel()
for (scale, file) in [(1.0, "background.png"), (2.0, "background@2x.png")] {
    let url = out.appendingPathComponent(file)
    guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
    else { fatalError("cannot write \(url.path)") }
    // 72 dpi at 1x, 144 at 2x, so tiffutil pairs them as one HiDPI image.
    CGImageDestinationAddImage(dest, draw(scale: scale, panel: background),
                               [kCGImagePropertyDPIWidth: 72 * scale, kCGImagePropertyDPIHeight: 72 * scale] as CFDictionary)
    guard CGImageDestinationFinalize(dest) else { fatalError("cannot write \(url.path)") }
}
