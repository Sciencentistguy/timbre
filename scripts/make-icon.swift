// Draws the app icon: a response curve with a handle on each band.
// Usage: swift scripts/make-icon.swift <output.icns>
import AppKit
import ImageIO
import UniformTypeIdentifiers

let output = URL(filePath: CommandLine.arguments[1])

func drawIcon() {
    let tile = NSRect(x: 100, y: 100, width: 824, height: 824)
    NSBezierPath(roundedRect: tile, xRadius: 185, yRadius: 185).addClip()
    NSGradient(starting: NSColor(srgbRed: 0.27, green: 0.20, blue: 0.55, alpha: 1),
               ending: NSColor(srgbRed: 0.11, green: 0.09, blue: 0.27, alpha: 1))!.draw(in: tile, angle: -90)

    NSColor.white.withAlphaComponent(0.12).setFill()
    for step in 1...4 {
        NSRect(x: 100 + Double(step) * 824 / 5 - 3, y: 100, width: 6, height: 824).fill()
    }
    NSRect(x: 100, y: 509, width: 824, height: 6).fill()

    func height(_ x: Double) -> Double {
        let bump = { (centre: Double, width: Double, gain: Double) in gain * exp(-pow((x - centre) / width, 2)) }
        return 512 + bump(300, 120, 210) + bump(560, 95, -190) + bump(760, 90, 130)
    }
    let curve = NSBezierPath()
    curve.move(to: NSPoint(x: 80, y: height(80)))
    for x in stride(from: 84.0, through: 944, by: 4) { curve.line(to: NSPoint(x: x, y: height(x))) }
    let fill = curve.copy() as! NSBezierPath
    fill.line(to: NSPoint(x: 944, y: 80))
    fill.line(to: NSPoint(x: 80, y: 80))
    NSColor(srgbRed: 1, green: 0.62, blue: 0.35, alpha: 0.22).setFill()
    fill.fill()
    curve.lineWidth = 34
    NSColor(srgbRed: 1, green: 0.66, blue: 0.38, alpha: 1).setStroke()
    curve.stroke()
    for x in [300.0, 560, 760] {
        let handle = NSBezierPath(ovalIn: NSRect(x: x - 46, y: height(x) - 46, width: 92, height: 92))
        NSColor.white.setFill()
        handle.fill()
    }
}

let sizes = [16, 32, 128, 256, 512].flatMap { [($0, 1), ($0, 2)] }
let icon = CGImageDestinationCreateWithURL(output as CFURL, UTType.icns.identifier as CFString, sizes.count, nil)!
for (points, scale) in sizes {
    let pixels = points * scale
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let transform = NSAffineTransform()
    transform.scale(by: Double(pixels) / 1024)
    transform.concat()
    drawIcon()
    // The resolution tells a 32-pixel icon from a 16-point one at double scale.
    let resolution = [kCGImagePropertyDPIWidth: 72 * scale, kCGImagePropertyDPIHeight: 72 * scale]
    CGImageDestinationAddImage(icon, bitmap.cgImage!, resolution as CFDictionary)
}
guard CGImageDestinationFinalize(icon) else { fatalError("Could not write \(output.path)") }
