@import ScoopProbe;
@import UIKit;

#include <stdio.h>
#include <stdlib.h>

static NetworkProbe probe;
static __weak UIWindowScene *activeScene;
static BOOL waitForForeground, receivedBackground, resumed, ready;

static void sendOperation(int operation) {
    if (!probe.scene(probe.context, (__bridge void *)activeScene, operation))
        exit(1);
}

static void report(int32_t phase) {
    if (!NSThread.isMainThread || phase < 0)
        exit(1);
    // The current pump returns before foreground work or disconnection is delivered.
    dispatch_async(dispatch_get_main_queue(), ^{
        if (phase == 1) {
            puts("scoop-ios-network-ready");
            ready = YES;
            if (!waitForForeground || resumed)
                sendOperation(2);
        } else if (phase == 2) {
            sendOperation(3);
        } else if (phase == 3) {
            puts("scoop-ios-network-ok");
            fflush(stdout);
            exit(0);
        }
        fflush(stdout);
    });
}

@interface NetworkDelegate : UIResponder <UIApplicationDelegate>
@end
@implementation NetworkDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)options {
    NSArray<NSString *> *arguments = NSProcessInfo.processInfo.arguments;
    waitForForeground = [arguments containsObject:@"--lifecycle"];
    NSUInteger i = [arguments indexOfObject:@"--system-url"];
    if (i != NSNotFound && i + 1 >= arguments.count)
        return NO;
    NetworkHost host = {report, i == NSNotFound ? NULL : arguments[i + 1].UTF8String};
    ScoopAppError error = {0};
    if (scoop_app_init(&host, &probe, &error) != SCOOP_APP_INIT_OK) {
        if (error.bytes)
            fwrite(error.bytes, 1, error.length, stderr);
        exit(1);
    }
    return YES;
}
@end

@interface NetworkScene : UIResponder <UIWindowSceneDelegate>
@end
@implementation NetworkScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    activeScene = (UIWindowScene *)scene;
    sendOperation(1);
}
- (void)sceneDidEnterBackground:(UIScene *)scene {
    receivedBackground = YES;
    resumed = NO;
    if (waitForForeground) {
        puts("scoop-ios-network-background");
        fflush(stdout);
    }
}
- (void)sceneDidBecomeActive:(UIScene *)scene {
    if (!receivedBackground) return;
    receivedBackground = NO;
    resumed = YES;
    if (ready && waitForForeground)
        sendOperation(2);
}
- (void)sceneDidDisconnect:(UIScene *)scene { sendOperation(3); }
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(NetworkDelegate.class));
    }
}
