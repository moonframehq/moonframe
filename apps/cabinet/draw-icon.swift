// Run from the repository: swift apps/cabinet/draw-icon.swift
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let size = 1024.0
let space = CGColorSpace(name: CGColorSpace.sRGB)!

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
        green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255,
        alpha: alpha
    )
}

func rounded(_ rect: CGRect, _ radius: CGFloat) -> CGPath {
    CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

func fill(_ cx: CGContext, _ rect: CGRect, _ radius: CGFloat, _ fill: CGColor) {
    cx.addPath(rounded(rect, radius))
    cx.setFillColor(fill)
    cx.fillPath()
}

func fillGradient(
    _ cx: CGContext,
    _ path: CGPath,
    _ colors: [UInt32],
    locations: [CGFloat]? = nil,
    start: CGPoint,
    end: CGPoint
) {
    cx.saveGState()
    cx.addPath(path)
    cx.clip()
    let grad = CGGradient(
        colorsSpace: space,
        colors: colors.map { color($0) } as CFArray,
        locations: locations
    )!
    cx.drawLinearGradient(
        grad,
        start: start,
        end: end,
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )
    cx.restoreGState()
}

/// Convert a top-down rect (SVG coordinates) to CoreGraphics bottom-left coords.
func topRect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> CGRect {
    CGRect(x: x, y: size - y - h, width: w, height: h)
}

/// Smooth macOS folder back-plate with rounded top-left tab.
func folderBackPath() -> CGPath {
    let p = CGMutablePath()
    let y = { (svgY: CGFloat) in size - svgY }
    p.move(to: CGPoint(x: 224, y: y(274)))
    p.addCurve(
        to: CGPoint(x: 274, y: y(224)),
        control1: CGPoint(x: 224, y: y(246)),
        control2: CGPoint(x: 246, y: y(224))
    )
    p.addLine(to: CGPoint(x: 422, y: y(224)))
    p.addCurve(
        to: CGPoint(x: 492, y: y(262)),
        control1: CGPoint(x: 452, y: y(224)),
        control2: CGPoint(x: 468, y: y(238))
    )
    p.addLine(to: CGPoint(x: 518, y: y(290)))
    p.addLine(to: CGPoint(x: 750, y: y(290)))
    p.addCurve(
        to: CGPoint(x: 800, y: y(340)),
        control1: CGPoint(x: 778, y: y(290)),
        control2: CGPoint(x: 800, y: y(312))
    )
    p.addLine(to: CGPoint(x: 800, y: y(720)))
    p.addCurve(
        to: CGPoint(x: 750, y: y(770)),
        control1: CGPoint(x: 800, y: y(748)),
        control2: CGPoint(x: 778, y: y(770))
    )
    p.addLine(to: CGPoint(x: 274, y: y(770)))
    p.addCurve(
        to: CGPoint(x: 224, y: y(720)),
        control1: CGPoint(x: 246, y: y(770)),
        control2: CGPoint(x: 224, y: y(748))
    )
    p.closeSubpath()
    return p
}

let cx = CGContext(
    data: nil,
    width: Int(size),
    height: Int(size),
    bitsPerComponent: 8,
    bytesPerRow: 0,
    space: space,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
)!

// Base macOS squircle: dark anodized obsidian gradient.
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
cx.saveGState()
cx.setShadow(offset: CGSize(width: 0, height: -14), blur: 30, color: color(0x000000, 0.40))
fill(cx, body, 185, color(0x1b202c))
cx.restoreGState()

let bodyPath = rounded(body, 185)
fillGradient(
    cx,
    bodyPath,
    [0x2f3749, 0x1d222f, 0x121620],
    locations: [0.0, 0.52, 1.0],
    start: CGPoint(x: 160, y: 924),
    end: CGPoint(x: 864, y: 100)
)
cx.saveGState()
cx.addPath(bodyPath)
cx.clip()
let sheen = CGGradient(
    colorsSpace: space,
    colors: [color(0xffffff, 0.14), color(0xffffff, 0.0)] as CFArray,
    locations: [0.0, 1.0]
)!
cx.drawLinearGradient(sheen, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 560), options: [])
cx.setStrokeColor(color(0xffffff, 0.16))
cx.setLineWidth(4)
cx.addPath(rounded(body.insetBy(dx: 2, dy: 2), 183))
cx.strokePath()
cx.restoreGState()

// Back folder plate with top-left tab.
let backPath = folderBackPath()
cx.saveGState()
cx.setShadow(offset: CGSize(width: 0, height: -12), blur: 24, color: color(0x000000, 0.42))
cx.addPath(backPath)
cx.setFillColor(color(0x2563eb))
cx.fillPath()
cx.restoreGState()
fillGradient(
    cx,
    backPath,
    [0x60a5fa, 0x2563eb],
    start: CGPoint(x: 512, y: size - 224),
    end: CGPoint(x: 512, y: size - 520)
)

// Crisp white paper sheet peeking neatly above the front flap.
let sheet = topRect(256, 308, 512, 130)
cx.saveGState()
cx.setShadow(offset: CGSize(width: 0, height: -6), blur: 14, color: color(0x0a1c3d, 0.30))
fill(cx, sheet, 24, color(0xffffff, 0.94))
cx.restoreGState()

// Sculpted front Finder-blue folder body.
let front = topRect(200, 362, 624, 432)
let frontPath = rounded(front, 56)
cx.saveGState()
cx.setShadow(offset: CGSize(width: 0, height: -20), blur: 36, color: color(0x000000, 0.48))
fill(cx, front, 56, color(0x0a84ff))
cx.restoreGState()
fillGradient(
    cx,
    frontPath,
    [0x5cc8ff, 0x0a84ff, 0x0055cc],
    locations: [0.0, 0.50, 1.0],
    start: CGPoint(x: 240, y: front.maxY),
    end: CGPoint(x: 780, y: front.minY)
)
cx.saveGState()
cx.addPath(frontPath)
cx.clip()
let folderSheen = CGGradient(
    colorsSpace: space,
    colors: [color(0xffffff, 0.24), color(0xffffff, 0.0)] as CFArray,
    locations: [0.0, 1.0]
)!
cx.drawLinearGradient(
    folderSheen,
    start: CGPoint(x: front.midX, y: front.maxY),
    end: CGPoint(x: front.midX, y: front.midY),
    options: []
)
cx.setStrokeColor(color(0xffffff, 0.34))
cx.setLineWidth(4)
cx.addPath(rounded(front.insetBy(dx: 2, dy: 2), 54))
cx.strokePath()
cx.restoreGState()

// Subtle embossed treemap / compartment grid on the folder face.
let tiles: [(CGRect, CGFloat, CGFloat)] = [
    (topRect(256, 424, 276, 308), 28, 0.24),
    (topRect(554, 424, 214, 144), 26, 0.19),
    (topRect(554, 588, 100, 144), 24, 0.16),
    (topRect(672, 588, 96, 144), 24, 0.13),
]
for (tileRect, radius, alpha) in tiles {
    fill(cx, tileRect, radius, color(0xffffff, alpha))
    cx.saveGState()
    cx.setStrokeColor(color(0xffffff, alpha * 0.7))
    cx.setLineWidth(2)
    cx.addPath(rounded(tileRect.insetBy(dx: 1, dy: 1), radius - 1))
    cx.strokePath()
    cx.restoreGState()
}

let url = URL(fileURLWithPath: "apps/cabinet/icon.png")
let image = cx.makeImage()!
let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
CGImageDestinationAddImage(destination, image, nil)
precondition(CGImageDestinationFinalize(destination))
print(url.path)
