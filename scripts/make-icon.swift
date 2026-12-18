import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

guard CommandLine.arguments.count > 1 else {
    fatalError("usage: make-icon.swift output.png")
}

let pixels = 1024
let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
let context = CGContext(
    data: nil,
    width: pixels,
    height: pixels,
    bitsPerComponent: 8,
    bytesPerRow: 0,
    space: colorSpace,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
)!
context.setAllowsAntialiasing(true)
context.setShouldAntialias(true)
context.translateBy(x: 0, y: CGFloat(pixels))
context.scaleBy(x: 1, y: -1)

// Draw in the 256-unit master grid, mounted on the 824 px macOS icon body.
let bodyScale: CGFloat = 824.0 / 208.0
context.translateBy(x: 100 - 24 * bodyScale, y: 100 - 24 * bodyScale)
context.scaleBy(x: bodyScale, y: bodyScale)

let emerald = CGColor(srgbRed: 0.0, green: 195.0 / 255.0, blue: 137.0 / 255.0, alpha: 1)
let cream = CGColor(srgbRed: 1.0, green: 243.0 / 255.0, blue: 220.0 / 255.0, alpha: 1)
let ink = CGColor(srgbRed: 7.0 / 255.0, green: 55.0 / 255.0, blue: 45.0 / 255.0, alpha: 1)

let tile = CGPath(
    roundedRect: CGRect(x: 24, y: 24, width: 208, height: 208),
    cornerWidth: 47,
    cornerHeight: 47,
    transform: nil
)
context.addPath(tile)
context.setFillColor(emerald)
context.fillPath()

let medallion = CGPath(
    ellipseIn: CGRect(x: 128 - 88, y: 128 - 88, width: 176, height: 176),
    transform: nil
)
context.addPath(medallion)
context.setFillColor(cream)
context.fillPath()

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

context.saveGState()
context.translateBy(x: 111.5, y: 131.9)
context.scaleBy(x: 0.70, y: 0.70)
context.translateBy(x: -115, y: -141)
context.addPath(bird)
context.setFillColor(ink)
context.fillPath()
context.restoreGState()

context.setStrokeColor(ink)
context.setLineWidth(8)
context.setLineCap(.round)
let angle: CGFloat = 35 * .pi / 180
for radius: CGFloat in [9, 21] {
    let arc = CGMutablePath()
    arc.addArc(
        center: CGPoint(x: 166, y: 98),
        radius: radius,
        startAngle: -angle,
        endAngle: angle,
        clockwise: false
    )
    context.addPath(arc)
    context.strokePath()
}

let image = context.makeImage()!
let destination = CGImageDestinationCreateWithURL(
    URL(fileURLWithPath: CommandLine.arguments[1]) as CFURL,
    UTType.png.identifier as CFString,
    1,
    nil
)!
CGImageDestinationAddImage(destination, image, nil)
precondition(CGImageDestinationFinalize(destination))
