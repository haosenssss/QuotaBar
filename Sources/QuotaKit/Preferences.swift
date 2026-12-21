import Foundation
import Observation

@MainActor @Observable
final class Preferences {
    private let defaults: UserDefaults

    var refreshMode: RefreshMode {
        didSet { defaults.set(refreshMode.rawValue, forKey: "refreshMode") }
    }

    var selectedTab: PanelTab {
        didSet { defaults.set(selectedTab.rawValue, forKey: "selectedTab") }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        refreshMode = defaults.string(forKey: "refreshMode").flatMap(RefreshMode.init) ?? .automatic
        selectedTab = defaults.string(forKey: "selectedTab").flatMap(PanelTab.init) ?? .quota
    }
}
