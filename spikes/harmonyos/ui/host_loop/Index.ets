import probe from 'libscoop_bridge.so';

@Entry
@Component
struct Index {
  @State output: string = '';
  @State count: number = 0;
  @State visible: boolean = true;

  refresh(): void {
    this.output = probe.report();
  }

  build() {
    Column({ space: 12 }) {
      Text('Scoop UI host research').fontSize(20)
      Text(this.count.toString()).id('scoop-count')
      Button('Increment Scoop').id('scoop-increment').onClick(() => {
        this.count = probe.increment();
      })
      Text(this.output).id('scoop-ui-report').fontSize(12)
      Row({ space: 12 }) {
        Button('Refresh').id('scoop-ui-refresh').onClick(() => this.refresh())
        Button('One frame').id('scoop-ui-frame').onClick(() => {
          this.output = probe.requestFrame();
          setTimeout(() => this.refresh(), 300);
        })
      }
      Button('Toggle surface').id('scoop-ui-toggle').onClick(() => {
        this.visible = !this.visible;
        setTimeout(() => this.refresh(), 300);
      })
      if (this.visible) {
        XComponent({ id: 'scoop-ui-surface', type: XComponentType.SURFACE, libraryname: 'scoop_bridge' })
          .width('100%').height(96)
          .onLoad(() => {
            this.count = probe.value();
            this.output = probe.start(this.getUIContext());
            setTimeout(() => this.refresh(), 300);
          })
      }
    }
    .width('100%').height('100%').padding(20)
  }
}
