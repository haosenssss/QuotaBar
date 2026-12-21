import AppKit
import Observation

enum AppearanceMode: String, CaseIterable {
    case system, light, dark

    /// `nil` follows the system.
    var nsAppearance: NSAppearance? {
        switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }
}

@MainActor @Observable
final class Preferences {
    private let defaults: UserDefaults

    var refreshMode: RefreshMode {
        didSet { defaults.set(refreshMode.rawValue, forKey: "refreshMode") }
    }

    var appearance: AppearanceMode {
        didSet { defaults.set(appearance.rawValue, forKey: "appearance") }
    }

    /// Whether the Claude and GPT quota inside Gemini is unfolded.
    var showsOtherModels: Bool {
        didSet { defaults.set(showsOtherModels, forKey: "showsOtherModels") }
    }

    var selectedTab: PanelTab {
        didSet { defaults.set(selectedTab.rawValue, forKey: "selectedTab") }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        refreshMode = defaults.string(forKey: "refreshMode").flatMap(RefreshMode.init) ?? .automatic
        appearance = defaults.string(forKey: "appearance").flatMap(AppearanceMode.init) ?? .system
        showsOtherModels = defaults.bool(forKey: "showsOtherModels")
        selectedTab = defaults.string(forKey: "selectedTab").flatMap(PanelTab.init) ?? .quota
    }
}
