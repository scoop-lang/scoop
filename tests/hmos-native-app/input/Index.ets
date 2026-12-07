import bridge from 'libscoop_bridge.so';
import window from '@ohos.window';
import abilityAccessCtrl from '@ohos.abilityAccessCtrl';
import { KeyboardAvoidMode as UIKeyboardAvoidMode } from '@ohos.arkui.UIContext';

@Entry
@Component
struct Index {
  @State output: string = '';
  @State visible: boolean = true;
  @State clipboardPermission: string = 'Clipboard permission not requested';
  hostWindow?: window.Window;
  timer: number = -1;
  closed: boolean = false;
  x: number = 0;
  y: number = 0;
  surfaceWidth: number = 0;
  surfaceHeight: number = 0;
  keyboardRect?: window.Rect;
  keyboardVisible: boolean = false;
  hostKeys: number = 0;

  refresh(): void {
    this.output = `hostKeys=${this.hostKeys} ${bridge.action(1)}`;
  }
  async checkClipboard(): Promise<void> {
    const context = this.getUIContext().getHostContext();
    if (!context) { return; }
    const result = await abilityAccessCtrl.createAtManager().requestPermissionsFromUser(
      context, ['ohos.permission.READ_PASTEBOARD']);
    this.clipboardPermission = result.authResults[0] === 0 ? 'Clipboard allowed' : 'Clipboard denied';
    if (result.authResults[0] === 0) { bridge.action(2, 201); }
  }
  shown = (info: window.KeyboardInfo): void => {
    this.keyboardVisible = true;
    this.keyboardRect = info.endRect;
    this.publishKeyboard();
  };
  hidden = (): void => {
    this.keyboardVisible = false;
    this.keyboardRect = undefined;
    this.publishKeyboard();
  };
  heightChanged = (height: number): void => {
    this.keyboardVisible = height > 0;
    if (height <= 0) {
      this.keyboardRect = undefined;
    } else if (this.hostWindow) {
      const area = this.hostWindow.getWindowAvoidArea(window.AvoidAreaType.TYPE_KEYBOARD);
      if (area.bottomRect.height > 0) { this.keyboardRect = area.bottomRect; }
    }
    this.publishKeyboard();
  };
  publishKeyboard(): void {
    if (this.closed) { return; }
    const rect = this.keyboardRect;
    if (!this.keyboardVisible) { bridge.keyboard(1, 0, 0, 0, 0); return; }
    if (!rect) { bridge.keyboard(2, 0, 0, 0, 0); return; }
    const scale = this.getUIContext().vp2px(1);
    const left = Math.max(this.x, rect.left);
    const top = Math.max(this.y, rect.top);
    const right = Math.min(this.x + this.surfaceWidth, rect.left + rect.width);
    const bottom = Math.min(this.y + this.surfaceHeight, rect.top + rect.height);
    if (right <= left || bottom <= top) { bridge.keyboard(2, 0, 0, 0, 0); return; }
    bridge.keyboard(3, (left - this.x) / scale, (top - this.y) / scale,
      (right - left) / scale, (bottom - top) / scale);
  }
  async observeWindow(): Promise<void> {
    const context = this.getUIContext().getHostContext();
    if (!context) { return; }
    this.hostWindow = await window.getLastWindow(context);
    this.hostWindow.on('keyboardDidShow', this.shown);
    this.hostWindow.on('keyboardDidHide', this.hidden);
    this.hostWindow.on('keyboardHeightChange', this.heightChanged);
  }
  aboutToAppear(): void {
    this.getUIContext().setKeyboardAvoidMode(UIKeyboardAvoidMode.NONE);
    this.observeWindow();
    // Test reporting must not take focus away from the real input method.
    this.timer = setInterval(() => this.refresh(), 200);
  }
  aboutToDisappear(): void {
    clearInterval(this.timer);
    this.hostWindow?.off('keyboardDidShow', this.shown);
    this.hostWindow?.off('keyboardDidHide', this.hidden);
    this.hostWindow?.off('keyboardHeightChange', this.heightChanged);
  }
  handleKey(event: KeyEvent): void {
    this.hostKeys++;
    const flags = (event.getModifierKeyState?.(['Ctrl']) ? 1 : 0) |
      (event.getModifierKeyState?.(['Shift']) ? 2 : 0) |
      (event.getModifierKeyState?.(['Alt']) ? 4 : 0) | (event.metaKey ? 16 : 0) |
      (event.isCapsLockOn ? 32 : 0) | (event.isNumLockOn ? 64 : 0) |
      (event.isScrollLockOn ? 128 : 0);
    bridge.key(event.keyCode, event.type === KeyType.Down ? 1 : 0, event.unicode ?? 0, flags);
    event.stopPropagation();
  }
  build() {
    Column({ space: 8 }) {
      Text('Scoop input verification').fontSize(16)
      Text(this.output).id('report').fontSize(8).height(100).width('100%')
      Text(this.clipboardPermission).id('clipboardPermission').fontSize(10)
      Row({ space: 8 }) {
        Button('Clipboard').id('clipboard').onClick(() => { this.checkClipboard(); })
        Button('Recreate').id('recreate').onClick(() => {
          this.visible = false;
          setTimeout(() => { this.visible = true; }, 300);
        })
        Button('Close').id('close').onClick(() => { this.closed = true; bridge.action(4); })
      }
      if (this.visible) {
        XComponent({ id: 'scoop-input', type: XComponentType.SURFACE, libraryname: 'scoop_bridge' })
          .id('surface').width('100%').layoutWeight(1).focusable(true).focusOnTouch(true).defaultFocus(true)
          .onLoad(() => {
            this.output = bridge.start(this.getUIContext(), this.getUIContext().vp2px(1));
            this.getUIContext().getFocusController().requestFocus('surface');
          })
          .onAreaChange((_, area) => {
            if (this.closed) { return; }
            const ui = this.getUIContext();
            this.x = ui.vp2px(Number(area.globalPosition.x));
            this.y = ui.vp2px(Number(area.globalPosition.y));
            this.surfaceWidth = Math.round(ui.vp2px(Number(area.width)));
            this.surfaceHeight = Math.round(ui.vp2px(Number(area.height)));
            bridge.action(13, this.x, this.y);
            bridge.action(9, this.surfaceWidth, this.surfaceHeight);
            this.publishKeyboard();
          })
          .onDestroy(() => { if (!this.closed) { bridge.action(7); } })
      }
    }.width('100%').height('100%').padding(16)
      .onKeyEvent((event: KeyEvent) => this.handleKey(event))
  }
}
