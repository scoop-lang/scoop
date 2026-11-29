# scoop.window.asyncio

将窗口业务回调与 `scoop.asyncio` 的结构化任务接在同一个 owner 线程上。
业务回调中用 `currentApplicationScope()` 启动任务；真正挂起后的恢复回到所属 executor，
后台线程仍不能直接操作 Window、Surface 或 UI 状态。
普通线程通过 ApplicationProxy.post 进入窗口业务回调，再启动需要 EventLoop Context 的任务；
仅捕获 scope 不会自动补充调用线程缺少的动态 Context。

桌面应用使用 `Application.runWithAsyncio(handler)`。iOS 宿主在主线程调用
`attachUIKitScene(scene, handler, onClosed)`，在场景断开时关闭返回的 Closeable。

## HarmonyOS

在 NAPI 主线程取得 `uv_loop_t` 后，调用 Unsafe
`attachHarmonyWindow(loop, handler, onConnected, onClosed)`。它异步创建
`scoop.window.hmos.HarmonyApplication` 与一个 Window，在同一个异步根作用域内调用
`onConnected(application, window)`。宿主在该回调中 bind 实际的 XComponent、ArkUI context
及已经取得的 Surface；这些原生对象必须保留到回调发生。

`SceneConnected`、输入、绘制和窗口 deadline 中可以使用 `currentApplicationScope()`。
普通前后台切换或 XComponent 重建只更新 / 重新绑定原有 Window，保留任务和业务状态。
页面真正断开时，在 owner 上 close 返回的连接。根任务取消也会请求关闭窗口。
`onClosed` 等待 Window.Destroyed、子任务清理、I/O 资源与宿主 watch 注销，调用一次；
宿主必须在此前继续运行事件循环。业务异常和清理失败通过其 Throwable 参数交付。
窗口 handler、proxy 和 deadline 的失败都进入相同的关闭流程。

需要自己组织窗口生命周期时，可以用 Unsafe
`scoop.window.asyncio.hmos.HarmonyEventLoopHost(loop)` 接入
`eventLoop().attach(host, onClosed)`。它观察 HMOS 后端的 epoll descriptor，通过系统 libuv 交付就绪回调，
仅借用通知资源，不读取 eventfd 或关闭 epoll；不在主线程运行阻塞的 `run`。原生等待线程以阻塞 `poll` 观察就绪，再通过 `uv_async` 回到主线程；这也适用于系统拒绝继续嵌套 epoll 的真机。移除等待线程退休和异步 handle 关闭；首次工作及注销不依赖 ArkTS 定时器或 UI 轮询。

真实 HAP 的 TCP、timer、工作线程唤醒、窗口 lease 与异步关闭用例见
[宿主验证](../../../tests/hmos-native-app/asyncio/README.md)。
