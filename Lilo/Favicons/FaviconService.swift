import CoreGraphics
import Foundation
import ImageIO

/// Favicon encoding and dominant-color analysis; the profile's lilo-core keeps the icons.
enum FaviconService {

    // MARK: - Encoding

    /// Target favicon size in pixels: what a Retina sidebar draws, so a 2x window never needs a bigger one. Larger icons
    /// are downscaled at extraction, as every tab payload embeds them.
    nonisolated static let maxFaviconPixels = 64
    /// SVG icons are kept as is, so their bytes are capped instead: every tab payload embeds them.
    nonisolated static let maxSVGFaviconBytes = 16 * 1024

    /// Bytes WebKit loaded for a link icon. Its declared type is the page's word, so the bytes decide:
    /// rasters become a downscaled PNG, SVG stays as is up to `maxSVGFaviconBytes`, anything else
    /// (a soft-404 page, an oversized SVG) is rejected so the next link icon is tried.
    nonisolated static func encodedFavicon(data: Data) -> (dataURL: String, png: Data?)? {
        if let png = downscaledPNG(data: data, maxPixels: maxFaviconPixels) {
            return ("data:image/png;base64," + png.base64EncodedString(), png)
        }
        guard data.count <= maxSVGFaviconBytes,
              let head = String(data: data.prefix(1024), encoding: .utf8)?.lowercased(), head.contains("<svg") else { return nil }
        return ("data:image/svg+xml;base64," + data.base64EncodedString(), nil)
    }

    /// Decodes `data` and, if its largest dimension exceeds `maxPixels`, returns a PNG re-encoding
    /// downscaled to fit `maxPixels` (aspect preserved, never upscaled). Returns `nil` if the image
    /// can't be decoded/re-encoded, so callers can fall back to the original bytes.
    nonisolated static func downscaledPNG(data: Data, maxPixels: Int) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        // Thumbnail honors the max pixel size and aspect ratio and won't upscale a smaller icon.
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels
        ]
        guard let thumb = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }

        let mutableData = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(mutableData, "public.png" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, thumb, nil)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return mutableData as Data
    }

    // MARK: - Dominant Color

    /// Returns the most visually prominent color from a base64 `data:image/...` URL as a hex string.
    /// Downsamples to 8×8 and picks the pixel with the highest HSV saturation.
    /// Falls back to the darkest non-white pixel for achromatic icons (GitHub, etc.).
    nonisolated static func dominantColor(from dataURL: String) -> String? {
        guard dataURL.hasPrefix("data:image/"),
              let commaIndex = dataURL.firstIndex(of: ",") else { return nil }
        let base64 = String(dataURL[dataURL.index(after: commaIndex)...])
        guard let imageData = Data(base64Encoded: base64, options: .ignoreUnknownCharacters) else { return nil }

        guard let source = CGImageSourceCreateWithData(imageData as CFData, nil) else { return nil }
        // Multi-resolution sources (.ico etc.) carry many frames; read dimensions from the
        // properties (no decode) and decode only the winning frame.
        var bestIndex = 0
        var bestArea = 0
        for i in 0..<CGImageSourceGetCount(source) {
            guard let properties = CGImageSourceCopyPropertiesAtIndex(source, i, nil) as? [String: Any],
                  let width = properties["PixelWidth"] as? Int,
                  let height = properties["PixelHeight"] as? Int else { continue }
            let area = width * height
            if area > bestArea { bestArea = area; bestIndex = i }
        }
        guard let cgImage = CGImageSourceCreateImageAtIndex(source, bestIndex, nil) else { return nil }
        return dominantColor(of: cgImage)
    }

    /// Same as `dominantColor(from:)` for PNG bytes already in hand (the downscaled favicon):
    /// skips the base64 decode and the multi-index scan (the thumbnail is single-image).
    nonisolated static func dominantColor(fromPNG data: Data) -> String? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(source, 0, nil) else { return nil }
        return dominantColor(of: cgImage)
    }

    nonisolated static func dominantColor(of cgImage: CGImage) -> String? {
        guard let context = unsafe CGContext(
            data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 8 * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return nil }

        // Composite on white so transparent icons produce visible pixels to sample.
        context.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        context.draw(cgImage, in: CGRect(x: 0, y: 0, width: 8, height: 8))

        guard let pixelData = unsafe context.data else { return nil }
        let pixels = unsafe pixelData.bindMemory(to: UInt8.self, capacity: 8 * 8 * 4)

        var bestSat: CGFloat = 0
        var bestR: UInt8 = 0, bestG: UInt8 = 0, bestB: UInt8 = 0

        for i in 0..<64 {
            let o = i * 4
            let a = unsafe pixels[o + 3]
            guard a > 20 else { continue }
            let af = CGFloat(a) / 255.0
            let r = unsafe min(CGFloat(pixels[o]) / 255.0 / af, 1.0)
            let g = unsafe min(CGFloat(pixels[o + 1]) / 255.0 / af, 1.0)
            let b = unsafe min(CGFloat(pixels[o + 2]) / 255.0 / af, 1.0)
            let maxC = max(r, g, b), minC = min(r, g, b)
            let sat = maxC == 0 ? 0 : (maxC - minC) / maxC
            if sat > bestSat { bestSat = sat; bestR = UInt8(r * 255); bestG = UInt8(g * 255); bestB = UInt8(b * 255) }
        }

        if bestSat > 0.12 {
            return unsafe String(format: "#%02X%02X%02X", bestR, bestG, bestB)
        }

        // Achromatic fallback: darkest non-near-white pixel
        var bestDist: CGFloat = -1
        var fbR: UInt8 = 0, fbG: UInt8 = 0, fbB: UInt8 = 0
        for i in 0..<64 {
            let o = i * 4
            let r = unsafe CGFloat(pixels[o]) / 255.0
            let g = unsafe CGFloat(pixels[o + 1]) / 255.0
            let b = unsafe CGFloat(pixels[o + 2]) / 255.0
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
            guard lum < 0.85 else { continue }
            let dist = abs(lum - 0.5)
            if dist > bestDist { bestDist = dist; fbR = UInt8(r * 255); fbG = UInt8(g * 255); fbB = UInt8(b * 255) }
        }
        guard bestDist >= 0 else { return nil }
        return unsafe String(format: "#%02X%02X%02X", fbR, fbG, fbB)
    }
}
