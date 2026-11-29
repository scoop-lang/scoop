
- (void)scene:(UIScene *)scene openURLContexts:(NSSet<UIOpenURLContext *> *)contexts {
    for (UIOpenURLContext *context in contexts)
        _handleEvent(scene, ScoopSceneOpenURL, context);
}
