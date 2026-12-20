import AppKit

guard CommandLine.arguments.count > 2 else {
    fatalError("usage: make-tray-icons.swift app-icon.png output-dir")
}

let appIconPath = CommandLine.arguments[1]
let outDir = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
try FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)

func render(width: Int, height: Int, _ draw: () -> Void) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: width,
        pixelsHigh: height,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSColor.clear.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()
    draw()
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

func write(_ data: Data, _ name: String) throws {
    try data.write(to: outDir.appendingPathComponent(name))
}

// The macOS menu bar uses the Songbird Seal tenca silhouette as a template
// image, with the same bird in red while recording. Drawn at 2x into 36x36
// so the status item shows an 18pt-tall icon.
let bird = CGMutablePath()
bird.move(to: CGPoint(x: 180, y: 94))
bird.addCurve(to: CGPoint(x: 137, y: 79), control1: CGPoint(x: 169, y: 84), control2: CGPoint(x: 153, y: 78))
bird.addCurve(to: CGPoint(x: 102, y: 107), control1: CGPoint(x: 121, y: 80), control2: CGPoint(x: 108, y: 91))
bird.addCurve(to: CGPoint(x: 87, y: 155), control1: CGPoint(x: 96, y: 123), control2: CGPoint(x: 92, y: 140))
bird.addCurve(to: CGPoint(x: 52, y: 198), control1: CGPoint(x: 81, y: 172), control2: CGPoint(x: 68, y: 187))
bird.addCurve(to: CGPoint(x: 55, y: 202), control1: CGPoint(x: 48, y: 201), control2: CGPoint(x: 49, y: 205))
bird.addCurve(to: CGPoint(x: 101, y: 162), control1: CGPoint(x: 73, y: 192), control2: CGPoint(x: 88, y: 177))
bird.addCurve(to: CGPoint(x: 148, y: 156), control1: CGPoint(x: 115, y: 168), control2: CGPoint(x: 134, y: 166))
bird.addCurve(to: CGPoint(x: 167, y: 117), control1: CGPoint(x: 160, y: 147), control2: CGPoint(x: 168, y: 132))
bird.addCurve(to: CGPoint(x: 151, y: 92), control1: CGPoint(x: 166, y: 105), control2: CGPoint(x: 159, y: 96))
bird.addCurve(to: CGPoint(x: 180, y: 94), control1: CGPoint(x: 161, y: 94), control2: CGPoint(x: 171, y: 94))
bird.closeSubpath()
let birdScale: CGFloat = 30.0 / 128.0
var birdTransform = CGAffineTransform(
    a: birdScale,
    b: 0,
    c: 0,
    d: -birdScale,
    tx: 18 - 116 * birdScale,
    ty: 18 + 140.5 * birdScale
)
let trayBird = bird.copy(using: &birdTransform)!
let idle = render(width: 36, height: 36) {
    NSColor.black.setFill()
    NSBezierPath(cgPath: trayBird).fill()
}
try write(idle, "macos-idle.png")

let recording = render(width: 36, height: 36) {
    NSColor(srgbRed: 1.0, green: 0.23, blue: 0.19, alpha: 1).setFill()
    NSBezierPath(cgPath: trayBird).fill()
}
try write(recording, "macos-recording.png")

// Windows and Linux use the app icon with a red badge while recording.
let appIcon = NSImage(contentsOfFile: appIconPath)!
let badge = render(width: 32, height: 32) {
    appIcon.draw(in: NSRect(x: 0, y: 0, width: 32, height: 32), from: .zero, operation: .copy, fraction: 1)
    NSColor.white.setFill()
    NSBezierPath(ovalIn: NSRect(x: 17.5, y: 17.5, width: 13, height: 13)).fill()
    NSColor(srgbRed: 1.0, green: 0.23, blue: 0.19, alpha: 1).setFill()
    NSBezierPath(ovalIn: NSRect(x: 19.5, y: 19.5, width: 9, height: 9)).fill()
}
try write(badge, "color-recording.png")
