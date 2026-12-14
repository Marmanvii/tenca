import AppKit

guard CommandLine.arguments.count > 1 else {
    fatalError("usage: make-icon.swift output.png")
}

let size: CGFloat = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: Int(size),
    pixelsHigh: Int(size),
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

let body = NSRect(x: 100, y: 100, width: 824, height: 824)
let shape = NSBezierPath(roundedRect: body, xRadius: 188, yRadius: 188)
shape.addClip()

let top = NSColor(calibratedRed: 0.137, green: 0.345, blue: 0.282, alpha: 1)
let bottom = NSColor(calibratedRed: 0.063, green: 0.212, blue: 0.180, alpha: 1)
NSGradient(starting: top, ending: bottom)!.draw(in: body, angle: -90)

let cream = NSColor(calibratedRed: 0.957, green: 0.914, blue: 0.827, alpha: 1)
let warm = NSColor(calibratedRed: 0.902, green: 0.659, blue: 0.361, alpha: 1)

for (index, radius) in [72.0, 132.0, 192.0].enumerated() {
    let arc = NSBezierPath()
    arc.appendArc(withCenter: NSPoint(x: 625, y: 555), radius: radius, startAngle: -32, endAngle: 32)
    arc.lineWidth = 30
    arc.lineCapStyle = .round
    warm.withAlphaComponent(index == 2 ? 0.55 : 0.9).setStroke()
    arc.stroke()
}

let birdPoint = NSSize(width: 520, height: 520)
let symbol = NSImage(systemSymbolName: "bird.fill", accessibilityDescription: nil)!
let config = NSImage.SymbolConfiguration(pointSize: 520, weight: .regular)
let bird = symbol.withSymbolConfiguration(config)!

let tinted = NSImage(size: birdPoint)
tinted.lockFocus()
bird.draw(in: NSRect(origin: .zero, size: birdPoint))
cream.set()
NSRect(origin: .zero, size: birdPoint).fill(using: .sourceAtop)
tinted.unlockFocus()

tinted.draw(in: NSRect(x: 170, y: 255, width: 560, height: 560), from: .zero, operation: .sourceOver, fraction: 1.0)

NSGraphicsContext.restoreGraphicsState()
let png = rep.representation(using: .png, properties: [:])!
try! png.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
