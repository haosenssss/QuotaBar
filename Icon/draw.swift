// Draws the app icon. After a change, from app/:
//   swiftc Icon/draw.swift -o /tmp/draw-icon && /tmp/draw-icon /tmp/AppIcon.iconset && iconutil -c icns /tmp/AppIcon.iconset -o Icon/AppIcon.icns
import AppKit

struct Bar {
    let level: CGFloat
    let color: NSColor
}

func color(_ hex: Int, alpha: CGFloat = 1) -> NSColor {
    NSColor(
        srgbRed: CGFloat(hex >> 16 & 255) / 255,
        green: CGFloat(hex >> 8 & 255) / 255,
        blue: CGFloat(hex & 255) / 255,
        alpha: alpha
    )
}

let bars = [
    Bar(level: 0.58, color: color(0xd97757)),
    Bar(level: 0.86, color: color(0x788c5d)),
    Bar(level: 0.38, color: color(0x6a9bcc)),
]

func pill(_ rect: NSRect) -> NSBezierPath {
    NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2)
}

func drawPlate(unit: CGFloat) {
    let body = NSRect(x: 100 * unit, y: 100 * unit, width: 824 * unit, height: 824 * unit)
    let shape = NSBezierPath(roundedRect: body, xRadius: 186 * unit, yRadius: 186 * unit)
    NSGraphicsContext.saveGraphicsState()
    let shadow = NSShadow()
    shadow.shadowColor = color(0x000000, alpha: 0.28)
    shadow.shadowBlurRadius = 22 * unit
    shadow.shadowOffset = NSSize(width: 0, height: -10 * unit)
    shadow.set()
    color(0xf3f1ea).setFill()
    shape.fill()
    NSGraphicsContext.restoreGraphicsState()
    NSGradient(starting: color(0xffffff), ending: color(0xf3f1ea))?.draw(in: shape, angle: -90)
    let edge = NSBezierPath(roundedRect: body.insetBy(dx: 2 * unit, dy: 2 * unit), xRadius: 184 * unit, yRadius: 184 * unit)
    edge.lineWidth = 4 * unit
    color(0x141413, alpha: 0.08).setStroke()
    edge.stroke()
}

func drawIcon(pixels: Int) {
    let unit = CGFloat(pixels) / 1024
    drawPlate(unit: unit)
    // Thin bars blur away at list sizes.
    let isSmall = pixels <= 32
    let height = (isSmall ? 124 : 100) * unit
    let gap = (isSmall ? 66 : 68) * unit
    let width = (isSmall ? 624 : 560) * unit
    let left = (1024 * unit - width) / 2
    let total = CGFloat(bars.count) * height + CGFloat(bars.count - 1) * gap
    for (index, bar) in bars.enumerated() {
        let y = 512 * unit + total / 2 - height - CGFloat(index) * (height + gap)
        color(0xe0ddd0).setFill()
        pill(NSRect(x: left, y: y, width: width, height: height)).fill()
        bar.color.setFill()
        pill(NSRect(x: left, y: y, width: width * bar.level, height: height)).fill()
    }
}

func writePNG(pixels: Int, to url: URL) throws {
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    ) else { throw CocoaError(.fileWriteUnknown) }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    drawIcon(pixels: pixels)
    NSGraphicsContext.current?.flushGraphics()
    guard let data = bitmap.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
    try data.write(to: url)
}

guard CommandLine.arguments.count == 2 else { fatalError("usage: draw-icon <folder.iconset>") }
let folder = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    try writePNG(pixels: size, to: folder.appendingPathComponent("icon_\(size)x\(size).png"))
    try writePNG(pixels: size * 2, to: folder.appendingPathComponent("icon_\(size)x\(size)@2x.png"))
}
