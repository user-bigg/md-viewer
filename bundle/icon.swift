import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])

func draw(_ pixels: Int) -> Data {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.current = context
    let scale = CGFloat(pixels) / 1024
    context.cgContext.scaleBy(x: scale, y: scale)

    let page = NSBezierPath(roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 186, yRadius: 186)
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.28)
    shadow.shadowBlurRadius = 24
    shadow.shadowOffset = NSSize(width: 0, height: -12)
    context.saveGraphicsState()
    shadow.set()
    NSColor.white.setFill()
    page.fill()
    context.restoreGraphicsState()
    NSGradient(starting: .white, ending: NSColor(white: 0.94, alpha: 1))!.draw(in: page, angle: -90)

    let hash: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 400, weight: .semibold),
        .foregroundColor: NSColor(srgbRed: 0.16, green: 0.42, blue: 0.87, alpha: 1),
    ]
    let mark = NSAttributedString(string: "#", attributes: hash)
    mark.draw(at: NSPoint(x: 212, y: 410))
    NSColor(white: 0.16, alpha: 1).setFill()
    NSBezierPath(roundedRect: NSRect(x: 520, y: 596, width: 270, height: 64), xRadius: 32, yRadius: 32).fill()
    NSColor(white: 0.70, alpha: 1).setFill()
    for (y, width) in [(420.0, 566.0), (318.0, 566.0), (216.0, 360.0)] {
        NSBezierPath(roundedRect: NSRect(x: 224, y: y, width: width, height: 44), xRadius: 22, yRadius: 22).fill()
    }
    context.flushGraphics()
    return bitmap.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try draw(size).write(to: folder.appendingPathComponent("icon_\(size)x\(size).png"))
    try draw(size * 2).write(to: folder.appendingPathComponent("icon_\(size)x\(size)@2x.png"))
}
