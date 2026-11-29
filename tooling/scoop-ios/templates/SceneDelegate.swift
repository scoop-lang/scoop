import UIKit

final class SceneDelegate: ScoopSceneHost<CounterSceneEvents> {}

enum CounterSceneEvents: ScoopSceneEventHandling {
    static func handle(_ event: ScoopSceneEvent, in scene: UIScene, payload: AnyObject?) {
        AppDelegate.send(event.rawValue, from: scene, payload: payload)
        if event == .connect, let view = (scene as? UIWindowScene)?.keyWindow?.rootViewController?.view {
            // Composite the transparent Metal content over the same backdrop across the safe area.
            view.isOpaque = false
            view.backgroundColor = .secondarySystemBackground
        }
    }
}
