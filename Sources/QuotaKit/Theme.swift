import AppKit
import SwiftUI

enum Theme {
    static let bg = Color(light: 0xFAF9F5, dark: 0x1B1A18)
    static let card = Color(light: 0xFFFFFF, dark: 0x252421)
    static let ink = Color(light: 0x141413, dark: 0xFAF9F5)
    static let muted = Color(light: 0x73716A, dark: 0xA5A298)
    static let line = Color(light: 0xE8E6DC, dark: 0x37352F)
    static let track = Color(light: 0xECEAE1, dark: 0x38362F)

    static let ok = Color(light: 0x788C5D, dark: 0x93A876)
    static let low = Color(light: 0xD97757, dark: 0xE08A6B)
    static let critical = Color(light: 0xB23A2A, dark: 0xE2604C)
    static let lowText = Color(light: 0xB4522F, dark: 0xEB9D81)

    static let claudeBrand = Color(hex: 0xD97757)
    static let geminiBrand = Color(hex: 0x6A9BCC)

    static let heat0 = Color(light: 0xEFEDE5, dark: 0x32302B)
    static let heat1 = Color(light: 0xF5D9CD, dark: 0x553529)
    static let heat2 = Color(light: 0xEAB49E, dark: 0x8C4D37)
    static let heat3 = Color(light: 0xD97757, dark: 0xD97757)
    static let heat4 = Color(light: 0xA34A2C, dark: 0xF6BFA9)

    static func heat(_ level: Int) -> Color {
        switch level {
        case 1: heat1
        case 2: heat2
        case 3: heat3
        case 4...: heat4
        default: heat0
        }
    }

    static func bar(_ level: Level) -> Color {
        switch level {
        case .ok: ok
        case .low: low
        case .critical: critical
        }
    }

    static func text(_ level: Level) -> Color {
        switch level {
        case .ok: ink
        case .low: lowText
        case .critical: critical
        }
    }
}

extension Font {
    enum PoppinsWeight: String {
        case regular = "Regular"
        case medium = "Medium"
        case semibold = "SemiBold"
    }

    static func poppins(_ size: CGFloat, _ weight: PoppinsWeight = .regular) -> Font {
        .custom("Poppins-\(weight.rawValue)", fixedSize: size)
    }

    static func lora(_ size: CGFloat) -> Font {
        .custom("Lora-Medium", fixedSize: size)
    }

    /// macOS loads the bundled ttf files by itself, but not this web font.
    @discardableResult
    static func registerLora(in fonts: URL) -> Bool {
        CTFontManagerRegisterFontsForURL(fonts.appendingPathComponent("lora-500.woff2") as CFURL, .process, nil)
    }
}

extension Color {
    init(hex: UInt32) {
        self.init(nsColor: NSColor(hex: hex))
    }

    init(light: UInt32, dark: UInt32) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            NSColor(hex: appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light)
        })
    }
}

private extension NSColor {
    convenience init(hex: UInt32) {
        self.init(
            srgbRed: CGFloat(hex >> 16 & 0xFF) / 255,
            green: CGFloat(hex >> 8 & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}
