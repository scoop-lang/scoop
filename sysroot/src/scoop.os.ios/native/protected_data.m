#import <UIKit/UIKit.h>
#include <stdbool.h>

// Query UIKit at call time; the value can change when the device locks or unlocks.
bool scoop_os_ios_protected_data_available(void) {
    return UIApplication.sharedApplication.protectedDataAvailable;
}
