@import UIKit;
@import ScoopApp;

static SceneApi app;
static BOOL appReady;

static void sendEvent(int32_t event, id sender) {
    if (appReady && !app.handle(app.context, (__bridge void *)sender, event))
        NSLog(@"Scoop could not handle UIKit event %d", event);
}

@interface CounterAppDelegate : UIResponder <UIApplicationDelegate>
@end

@implementation CounterAppDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    ScoopAppError error = {0};
    appReady = scoop_app_init((__bridge void *)application, &app, &error) == SCOOP_APP_INIT_OK;
    if (appReady)
        return YES;
    NSString *message = [[NSString alloc] initWithBytes:error.bytes
                                                length:error.length
                                              encoding:NSUTF8StringEncoding];
    NSLog(@"Scoop initialization failed: %@", message);
    return NO;
}
- (void)applicationWillTerminate:(UIApplication *)application {
    sendEvent(AppTerminate, application);
}
@end

@interface CounterSceneDelegate : UIResponder <UIWindowSceneDelegate>
@end

@implementation CounterSceneDelegate
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    sendEvent(SceneConnect, scene);
    UIView *view = ((UIWindowScene *)scene).keyWindow.rootViewController.view;
    // Composite the transparent Metal content over the same backdrop across the safe area.
    view.opaque = NO;
    view.backgroundColor = UIColor.secondarySystemBackgroundColor;
}
- (void)sceneDidDisconnect:(UIScene *)scene {
    sendEvent(SceneDisconnect, scene);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(CounterAppDelegate.class));
    }
}
