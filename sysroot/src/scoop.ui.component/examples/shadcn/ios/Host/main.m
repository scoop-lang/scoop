@import ScoopApp;
@import UIKit;
#import "../Generated/ScoopSceneHost.h"
#include <stdio.h>

static ScoopGalleryApi gallery;

@interface GalleryAppDelegate : UIResponder <UIApplicationDelegate>
@end
@implementation GalleryAppDelegate
- (BOOL)application:(UIApplication *)application
    didFinishLaunchingWithOptions:(NSDictionary *)options {
  ScoopAppError error = {0};
  if (scoop_app_init((__bridge void *)application, &gallery, &error) ==
      SCOOP_APP_INIT_OK)
    return YES;
  fprintf(stderr, "Scoop Gallery initialization failed: %.*s\n",
          (int)error.length, error.bytes);
  return NO;
}
@end

static void handleSceneEvent(UIScene *scene, ScoopSceneEvent event, id payload) {
  int32_t galleryEvent;
  switch (event) {
  case ScoopSceneConnect:
    galleryEvent = ScoopGalleryConnect;
    break;
  case ScoopSceneDisconnect:
    galleryEvent = ScoopGalleryDisconnect;
    break;
  default:
    return;
  }
  if (!gallery.scene(gallery.context, (__bridge void *)scene, galleryEvent))
    NSLog(@"Could not handle Scoop Gallery scene event %d", galleryEvent);
}

@interface GallerySceneDelegate : ScoopHostSceneDelegate
@end
@implementation GallerySceneDelegate
- (instancetype)init {
  return [super initWithEventHandler:handleSceneEvent];
}
@end

int main(int argc, char **argv) {
  @autoreleasepool {
    return UIApplicationMain(argc, argv, nil,
                             NSStringFromClass(GalleryAppDelegate.class));
  }
}
