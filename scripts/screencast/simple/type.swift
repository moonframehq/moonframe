// Draws a line of text in macOS's own font at any weight, which magick can't:
//   swift type.swift OUT.png "Text" SIZE WEIGHT TRACKING RRGGBB
// WEIGHT is AppKit's, from -1 to 1 (0.4 is bold); TRACKING is a part of SIZE.
import AppKit

let args = CommandLine.arguments
let size = Double(args[3])!, weight = Double(args[4])!, tracking = Double(args[5])!
let hex = Int(args[6], radix: 16)!
let color = NSColor(srgbRed: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255,
                    blue: Double(hex & 255) / 255, alpha: 1)
let text = NSAttributedString(string: args[2], attributes: [
    .font: NSFont.systemFont(ofSize: size, weight: NSFont.Weight(weight)),
    .kern: size * tracking, .foregroundColor: color,
])
let box = text.size()
let picture = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(box.width.rounded(.up)) + 8, pixelsHigh: Int(box.height.rounded(.up)),
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: picture)
text.draw(at: .zero)
NSGraphicsContext.current!.flushGraphics()
try picture.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[1]))
