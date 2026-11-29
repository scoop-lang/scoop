
    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        for context in contexts {
            Events.handle(.openURL, in: scene, payload: context)
        }
    }
