import bridge from 'libscoop_bridge.so';

@Entry
@Component
struct Index {
  @State output: string = '';
  @State visible: boolean = true;
  @State extent: number = 192;
  closed: boolean = false;

  refresh(): void { this.output = bridge.action(1); }
  action(operation: number): void {
    this.output = bridge.action(operation);
    setTimeout(() => this.refresh(), 800);
  }
  build() {
    Column({ space: 10 }) {
      Text('Scoop window and Surface').fontSize(20)
      Text(this.output).id('report').fontSize(12)
      Row({ space: 10 }) {
        Button('Refresh').id('refresh').onClick(() => this.refresh())
        Button('Frame').id('frame').onClick(() => this.action(2))
        Button('Animate').id('animate').onClick(() => this.action(3))
      }
      Row({ space: 10 }) {
        Button('Recreate').id('recreate').onClick(() => {
          this.visible = false;
          setTimeout(() => { this.visible = true; }, 250);
        })
        Button('Resize').id('resize').onClick(() => {
          this.extent = this.extent === 192 ? 96 : 192;
          setTimeout(() => this.refresh(), 400);
        })
        Button('Zero').id('zero').onClick(() => {
          this.extent = this.extent === 0 ? 192 : 0;
          setTimeout(() => this.action(8), 400);
        })
      }
      Row({ space: 10 }) {
        Button('Discard').id('discard').onClick(() => this.action(5))
        Button('Close').id('close').onClick(() => {
          this.closed = true;
          this.action(4);
        })
      }
      if (this.visible) {
        XComponent({ id: 'scoop-surface', type: XComponentType.SURFACE, libraryname: 'scoop_bridge' })
          .id('surface').width('100%').height(this.extent)
          .onLoad(() => {
            this.output = bridge.start(this.getUIContext(), this.getUIContext().vp2px(1));
            setTimeout(() => this.refresh(), 500);
          })
          .onAreaChange((_, area) => {
            if (!this.closed) {
              const ui = this.getUIContext();
              this.output = bridge.action(9, Math.round(ui.vp2px(Number(area.width))),
                Math.round(ui.vp2px(Number(area.height))));
            }
          })
          .onDestroy(() => { if (!this.closed) { bridge.action(7); } })
      }
    }.width('100%').height('100%').padding(20)
  }
}
