import ScoopApp
import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    private static var api = SceneApi()

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        var api = SceneApi()
        var error = ScoopAppError()
        let status = scoop_app_init(Unmanaged.passUnretained(application).toOpaque(), &api, &error)
        guard status == SCOOP_APP_INIT_OK else {
            let bytes = UnsafeBufferPointer(start: error.bytes, count: Int(error.length))
            NSLog("Scoop initialization failed: %@", String(decoding: bytes, as: UTF8.self))
            return false
        }
        Self.api = api
        return true
    }

    static func send(_ event: Int32, from sender: AnyObject, payload: AnyObject? = nil) {
        guard let handle = api.handle else { return }
        let result = withExtendedLifetime((sender, payload)) {
            handle(
                api.context, Unmanaged.passUnretained(sender).toOpaque(), event,
                payload.map { Unmanaged.passUnretained($0).toOpaque() })
        }
        if result == 0 {
            NSLog("Scoop could not handle UIKit event %d", event)
        }
    }

    func applicationWillTerminate(_ application: UIApplication) {
        Self.send(Int32(AppTerminate), from: application)
    }
}
