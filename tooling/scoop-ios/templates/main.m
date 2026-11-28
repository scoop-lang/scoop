@import UIKit;
@import ScoopApp;

static CounterApi counter;

@interface CounterAppDelegate : UIResponder <UIApplicationDelegate>
@end

@implementation CounterAppDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    ScoopAppError error = {0};
    if (scoop_app_init((__bridge void *)application, &counter, &error) == SCOOP_APP_INIT_OK)
        return YES;
    NSString *message = [[NSString alloc] initWithBytes:error.bytes
                                                length:error.length
                                              encoding:NSUTF8StringEncoding];
    NSLog(@"Scoop initialization failed: %@", message);
    return NO;
}
@end

@interface CounterController : UIViewController
@property(nonatomic, strong) UILabel *countLabel;
@end

@implementation CounterController
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    self.countLabel = [[UILabel alloc] init];
    self.countLabel.font = [UIFont preferredFontForTextStyle:UIFontTextStyleLargeTitle];
    self.countLabel.text = @"0";
    self.countLabel.accessibilityIdentifier = @"counter-value";

    UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
    [button setTitle:@"Increment" forState:UIControlStateNormal];
    button.accessibilityIdentifier = @"counter-increment";
    [button addTarget:self action:@selector(increment) forControlEvents:UIControlEventTouchUpInside];

    UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[self.countLabel, button]];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.alignment = UIStackViewAlignmentCenter;
    stack.spacing = 16;
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:stack];
    [NSLayoutConstraint activateConstraints:@[
        [stack.centerXAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.centerXAnchor],
        [stack.centerYAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.centerYAnchor],
    ]];
}

- (void)increment {
    self.countLabel.text = [@(counter.increment(counter.context)) stringValue];
}
@end

@interface CounterSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation CounterSceneDelegate
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window.rootViewController = [[CounterController alloc] init];
    [self.window makeKeyAndVisible];
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(CounterAppDelegate.class));
    }
}
