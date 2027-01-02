// Draws the page of pills as it fills, for pills.py:
//   swift pills.swift PAGE.json | ffmpeg -f rawvideo -pix_fmt bgra -s 1920x1080 -r 60 -i - OUT.mp4
// The camera starts close to the middle pill and pulls back as the others
// spring in around them, more and more at a time. A pill also jumps when the
// voice names it.
import AppKit

struct Pill: Decodable { let words, icon, back, ink: String; let named: Double? }
struct Page: Decodable { let paper: String; let seconds, fills: Double; let rows: [[Pill]] }

let page = try JSONDecoder().decode(Page.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
let wide = 1920, high = 1080, close = 2.7, full = 1.09
let tall = 88.0, gap = 16.0, side = 27.0, sign = 35.0, apart = 12.0

func color(_ hex: String) -> NSColor {
    let n = Int(hex.dropFirst(), radix: 16)!
    return NSColor(srgbRed: Double(n >> 16 & 255) / 255, green: Double(n >> 8 & 255) / 255, blue: Double(n & 255) / 255, alpha: 1)
}

struct Drawn { let at: CGPoint, size: CGSize, back: CGColor, line: CTLine, icon: CGImage; let named: Double?; var comes = 0.0 }

var pills: [Drawn] = []
for (i, row) in page.rows.enumerated() {
    let y = (Double(i) - Double(page.rows.count - 1) / 2) * (tall + gap)
    let lines = row.map { pill in
        CTLineCreateWithAttributedString(NSAttributedString(string: pill.words, attributes: [
            .font: NSFont.systemFont(ofSize: 32, weight: .semibold), .kern: -0.5, .foregroundColor: color(pill.ink)]))
    }
    let widths = lines.map { side * 2 + sign + apart + CTLineGetTypographicBounds($0, nil, nil, nil) }
    let across = widths.reduce(0, +) + gap * Double(row.count - 1)
    if across * full > 1860 {
        FileHandle.standardError.write("a row of pills is too wide, \(Int(across)): \(row[0].words)\n".data(using: .utf8)!)
        exit(1)
    }
    var x = -across / 2
    for (n, pill) in row.enumerated() {
        // Large enough to stay sharp close up.
        let image = NSImage(contentsOfFile: pill.icon)!
        let sharp = CGContext(data: nil, width: 120, height: 120, bitsPerComponent: 8, bytesPerRow: 0,
                              space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        NSGraphicsContext.current = NSGraphicsContext(cgContext: sharp, flipped: false)
        image.draw(in: NSRect(x: 0, y: 0, width: 120, height: 120))
        pills.append(Drawn(at: CGPoint(x: x + widths[n] / 2, y: -y), size: CGSize(width: widths[n], height: tall),
                           back: color(pill.back).cgColor, line: lines[n], icon: sharp.makeImage()!, named: pill.named))
        x += widths[n] + gap
    }
}
// From the middle out, on the screen's proportions, and faster and faster.
let order = pills.indices.sorted { hypot(pills[$0].at.x, pills[$0].at.y * 1.6) < hypot(pills[$1].at.x, pills[$1].at.y * 1.6) }
for (n, i) in order.enumerated() {
    pills[i].comes = 0.15 + (page.fills - 0.15) * pow(Double(n) / Double(order.count - 1), 0.8)
}

let context = CGContext(data: nil, width: wide, height: high, bitsPerComponent: 8, bytesPerRow: wide * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
let paper = color(page.paper).cgColor
let first = pills[order[0]].at
for frame in 0..<Int(page.seconds * 60) {
    let t = Double(frame) / 60
    let part = min(1, t / (page.fills + 0.4))
    let eased = part * part * (3 - 2 * part)
    let zoom = full * pow(close / full, 1 - eased) * (1 - 0.003 * t)
    context.setFillColor(paper)
    context.fill(CGRect(x: 0, y: 0, width: wide, height: high))
    context.saveGState()
    context.translateBy(x: Double(wide) / 2, y: Double(high) / 2)
    context.scaleBy(x: zoom, y: zoom)
    context.translateBy(x: -first.x * (1 - eased), y: -first.y * (1 - eased))
    // One that jumps is drawn over its neighbours.
    var order: [(Drawn, Double, Double)] = []
    for pill in pills where t > pill.comes {
        let since = t - pill.comes
        var size = 1 - 0.55 * exp(-9 * since) * cos(15 * since), jump = 0.0
        if let named = pill.named, t > named, t < named + 0.7 {
            jump = sin((t - named) / 0.7 * .pi)
            size += 0.16 * jump
        }
        order.append((pill, size, jump))
    }
    for (pill, size, _) in order.sorted(by: { $0.2 < $1.2 }) {
        context.saveGState()
        context.setAlpha(min(1, (t - pill.comes) / 0.12))
        context.translateBy(x: pill.at.x, y: pill.at.y)
        context.scaleBy(x: size, y: size)
        let w = pill.size.width
        context.addPath(CGPath(roundedRect: CGRect(x: -w / 2, y: -tall / 2, width: w, height: tall),
                               cornerWidth: tall / 2, cornerHeight: tall / 2, transform: nil))
        context.setFillColor(pill.back)
        context.fillPath()
        context.interpolationQuality = .high
        context.draw(pill.icon, in: CGRect(x: -w / 2 + side, y: -sign / 2, width: sign, height: sign))
        context.textPosition = CGPoint(x: -w / 2 + side + sign + apart, y: -11.5)
        CTLineDraw(pill.line, context)
        context.restoreGState()
    }
    context.restoreGState()
    FileHandle.standardOutput.write(Data(bytesNoCopy: context.data!, count: wide * high * 4, deallocator: .none))
}
