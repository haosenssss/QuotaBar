import Foundation
import Observation

@MainActor @Observable
final class Preferences {
    private let defaults: UserDefaults

    var refreshMode: RefreshMode {
        didSet { defaults.set(refreshMode.rawValue, forKey: "refreshMode") }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        refreshMode = defaults.string(forKey: "refreshMode").flatMap(RefreshMode.init) ?? .automatic
    }
}
