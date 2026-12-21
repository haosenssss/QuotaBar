import AppKit
import Testing
@testable import QuotaKit

@Suite("Preferences") @MainActor
struct PreferencesTests {
    private func withDefaults(_ body: (UserDefaults) -> Void) throws {
        let name = "quotabar-test-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        body(defaults)
    }

    @Test func appearanceFollowsTheSystemUntilChosen() throws {
        try withDefaults { defaults in
            #expect(Preferences(defaults: defaults).appearance == .system)
            defaults.set("sepia", forKey: "appearance")
            #expect(Preferences(defaults: defaults).appearance == .system)
        }
    }

    @Test func chosenAppearanceIsRemembered() throws {
        try withDefaults { defaults in
            Preferences(defaults: defaults).appearance = .dark
            #expect(Preferences(defaults: defaults).appearance == .dark)
        }
    }

    @Test func appearancesMapToSystemLooks() {
        #expect(AppearanceMode.system.nsAppearance == nil)
        #expect(AppearanceMode.light.nsAppearance?.name == .aqua)
        #expect(AppearanceMode.dark.nsAppearance?.name == .darkAqua)
    }
}
