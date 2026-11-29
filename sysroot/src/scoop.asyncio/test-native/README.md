# asyncio 原生测试辅助库

这个 Cone 只提供原生测试符号，Scoop 文件用于声明包，没有公开 Scoop API。native/fence_work.c 占用真实平台后端的工作槽，native/work.c 提供可控工作、结果和释放计数；导出函数旁说明调用及生命周期要求。

这是嵌套测试／辅助 Cone，不属于发行内置库清单，也不进入 SYSROOT/docs 的生产库站点。

Windows TTY 测试需要在独立、隐藏的 console 中启动 `scoop test`，允许其测试子进程继承该 console；标准流仍可重定向。测试辅助库直接打开 `CONIN$`／`CONOUT$`，不会创建可见窗口。外部 runner 用 `CREATE_NEW_CONSOLE` 和 `STARTF_USESHOWWINDOW`／`SW_HIDE` 启动；断开测试用 `FreeConsole`，结束后重新附着父进程的测试 console。POSIX 的 PTY hangup 和 controlling-terminal 检查只在 Unix 目标编译。

HMOS 的 `native/epoll` 辅助函数同时由所属 Cone 的 `test-platform/hmos` 用例调用。可以先在 Linux 使用完全相同的 epoll 生产源码运行原生生命周期测试；下面从仓库根执行，产物留在仓库外：

```sh
mkdir -p ~/repos/scoop-hmos-epoll-validation
clang -std=c11 -Wall -Wextra -Werror -fno-strict-aliasing -pthread \
  -DSCOOP_ASYNCIO_EPOLL=1 -DSCOOP_EPOLL_TEST_MAIN=1 \
  -include sysroot/src/scoop.asyncio/native/config.h \
  -g -O1 -fsanitize=address,undefined -fno-omit-frame-pointer \
  sysroot/src/scoop.asyncio/native/epoll/*.c \
  sysroot/src/scoop.asyncio/native/common/batch.c \
  sysroot/src/scoop.asyncio/native/common/tcp_batch.c \
  sysroot/src/scoop.asyncio/native/common/work.c \
  sysroot/src/scoop.asyncio/native/common/deadline.c \
  sysroot/src/scoop.platform/native/socket_addresses.c \
  sysroot/src/scoop.platform/native/socket_open.c \
  sysroot/src/scoop.asyncio/test-native/native/epoll/*.c \
  -o ~/repos/scoop-hmos-epoll-validation/epoll-native
ASAN_OPTIONS=detect_leaks=1 ~/repos/scoop-hmos-epoll-validation/epoll-native
```

这两个宏只用于该原生测试构建，Linux 的正式 Cone 仍选择 io_uring。模拟器复验使用普通 HAP 并声明 `ohos.permission.INTERNET`；HDC shell 的 socket 权限不能代替 HAP 结果。目标支持集和验收概要见 [HMOS asyncio](../../../../docs/harmonyos/ASYNCIO.md)。
