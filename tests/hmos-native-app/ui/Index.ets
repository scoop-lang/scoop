import bridge from 'libscoop_bridge.so';
import window from '@ohos.window';

@Entry
@Component
struct Index {
  @State output: string = '';
  @State visible: boolean = true;
  @State narrow: boolean = false;
  landscape: boolean = false;
  closed: boolean = false;

  refresh(): void { this.output = bridge.action(1); }
  action(operation: number): void {
    this.output = bridge.action(operation);
    setTimeout(() => this.refresh(), 300);
  }
  async changeOrientation(): Promise<void> {
    const context = this.getUIContext().getHostContext();
    if (context) {
      try {
        const host = await window.getLastWindow(context);
        this.landscape = !this.landscape;
        await host.setPreferredOrientation(this.landscape ? window.Orientation.LANDSCAPE : window.Orientation.PORTRAIT);
      } catch {
        this.output = 'Orientation change failed';
      }
    }
  }
  build() {
    Column({ space: 8 }) {
      Text('Scoop UI verification').fontSize(18)
      Text(this.output).id('report').fontSize(10)
      Row({ space: 8 }) {
        Button('Refresh').id('refresh').onClick(() => this.refresh())
        Button('Wake').id('wake').onClick(() => this.action(2))
        Button('AX').id('activate').onClick(() => this.action(10))
      }
      Row({ space: 8 }) {
        Button('Resize').id('resize').onClick(() => { this.narrow = !this.narrow; })
        Button('Rotate').id('rotate').onClick(() => { this.changeOrientation(); })
        Button('Recreate').id('recreate').onClick(() => {
          this.visible = false;
          setTimeout(() => { this.visible = true; }, 250);
        })
        Button('Close').id('close').onClick(() => {
          this.closed = true;
          this.action(4);
        })
      }
      if (this.visible) {
        XComponent({ id: 'scoop-ui', type: XComponentType.SURFACE, libraryname: 'scoop_bridge' })
          .id('surface').width(this.narrow ? '72%' : '100%').layoutWeight(1)
          .onLoad(() => {
            this.output = bridge.start(this.getUIContext(), this.getUIContext().vp2px(1));
            setTimeout(() => this.refresh(), 700);
          })
          .onAreaChange((_, area) => {
            if (!this.closed) {
              const ui = this.getUIContext();
              bridge.action(13, ui.vp2px(Number(area.globalPosition.x)), ui.vp2px(Number(area.globalPosition.y)));
              this.output = bridge.action(9, Math.round(ui.vp2px(Number(area.width))),
                Math.round(ui.vp2px(Number(area.height))));
            }
          })
          .onDestroy(() => { if (!this.closed) { bridge.action(7); } })
      }
    }.width('100%').height('100%').padding(16)
  }
}
