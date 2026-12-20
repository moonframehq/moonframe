// Persistent offscreen WKWebView renderer for the Moonmail pixel-fidelity harness.
// Reads one JSON object per line from stdin:
//   {"html_path": "...", "out_png": "...", "width": 720, "height": 540, "dark": false}
// Writes one JSON status line per request to stdout.
import AppKit
import WebKit

struct RenderJob: Decodable {
    let html_path: String
    let out_png: String
    let width: Double
    let height: Double
    let dark: Bool
}

final class FidelityPeer: NSObject, WKNavigationDelegate {
    let window: NSWindow
    let view: WKWebView
    var currentJob: RenderJob?
    var startNs: UInt64 = 0

    override init() {
        let bounds = NSRect(x: 0, y: 0, width: 720, height: 540)
        view = WKWebView(frame: bounds)
        window = NSWindow(
            contentRect: bounds,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        super.init()
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = view
        window.setFrameOrigin(NSPoint(x: -10000, y: -10000))
        window.orderFront(nil)
        view.navigationDelegate = self
    }

    func next() {
        guard let line = readLine() else { exit(0) }
        guard let data = line.data(using: .utf8),
              let job = try? JSONDecoder().decode(RenderJob.self, from: data)
        else {
            fputs("Invalid fidelity job JSON\n", stderr)
            exit(1)
        }
        currentJob = job
        let size = NSSize(width: job.width, height: job.height)
        window.setContentSize(size)
        view.frame = NSRect(origin: .zero, size: size)
        window.appearance = NSAppearance(named: job.dark ? .darkAqua : .aqua)

        let url = URL(fileURLWithPath: job.html_path)
        startNs = DispatchTime.now().uptimeNanoseconds
        let token = startNs
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) {
            if self.startNs == token {
                fputs("WKWebView timed out on \(job.html_path)\n", stderr)
                exit(7)
            }
        }
        view.loadFileURL(url, allowingReadAccessTo: url.deletingLastPathComponent())
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard let job = currentJob else { exit(2) }
        let config = WKSnapshotConfiguration()
        config.rect = NSRect(x: 0, y: 0, width: job.width, height: job.height)
        config.snapshotWidth = NSNumber(value: job.width)
        view.takeSnapshot(with: config) { image, error in
            let us = (DispatchTime.now().uptimeNanoseconds - self.startNs) / 1000
            guard let image else {
                fputs("WKWebView snapshot failed: \(error?.localizedDescription ?? "unknown")\n", stderr)
                exit(3)
            }
            guard let tiff = image.tiffRepresentation,
                  let bitmap = NSBitmapImageRep(data: tiff),
                  let png = bitmap.representation(using: .png, properties: [:])
            else {
                fputs("PNG encoding failed\n", stderr)
                exit(4)
            }
            do {
                try png.write(to: URL(fileURLWithPath: job.out_png))
            } catch {
                fputs("Failed to write PNG: \(error)\n", stderr)
                exit(5)
            }
            FileHandle.standardOutput.write(Data("{\"ok\":true,\"us\":\(us)}\n".utf8))
            DispatchQueue.main.async { self.next() }
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fputs("WKWebView navigation failed: \(error)\n", stderr)
        exit(6)
    }

    func webView(
        _ webView: WKWebView,
        didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        fputs("WKWebView provisional navigation failed: \(error)\n", stderr)
        exit(6)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let peer = FidelityPeer()
DispatchQueue.main.async { peer.next() }
app.run()
