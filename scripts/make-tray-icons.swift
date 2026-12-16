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

// Template image for the macOS menu bar: four rounded waveform bars, drawn
// at 2x into 36x36 so the status item shows an 18pt-tall icon.
let barHeights: [CGFloat] = [10, 22, 16, 26]
let barWidth: CGFloat = 4
let barGap: CGFloat = 3
let totalWidth = CGFloat(barHeights.count) * barWidth + CGFloat(barHeights.count - 1) * barGap
let startX = (36 - totalWidth) / 2
let idle = render(width: 36, height: 36) {
    NSColor.black.setFill()
    for (index, height) in barHeights.enumerated() {
        let x = startX + CGFloat(index) * (barWidth + barGap)
        let y = (36 - height) / 2
        NSBezierPath(roundedRect: NSRect(x: x, y: y, width: barWidth, height: height), xRadius: barWidth / 2, yRadius: barWidth / 2).fill()
    }
}
try write(idle, "macos-idle.png")

// Colored recording indicator for the macOS menu bar. The timer beside it
// comes from the status item title.
let recording = render(width: 36, height: 36) {
    NSColor(srgbRed: 1.0, green: 0.23, blue: 0.19, alpha: 1).setFill()
    NSBezierPath(ovalIn: NSRect(x: 8, y: 8, width: 20, height: 20)).fill()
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
