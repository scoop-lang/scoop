import bridge from 'libscoop_bridge.so';

@Entry
@Component
struct Index {
  @State output: string = '';
  aboutToAppear(): void {
    this.output = bridge.report(0);
    setTimeout(() => { this.output = bridge.report(0); }, 700);
  }
  build() {
    Column({ space: 20 }) {
      Text('Scoop Harmony asyncio').fontSize(22)
      Text(this.output).id('report').fontSize(16)
      Button('Refresh').id('refresh').onClick(() => { this.output = bridge.report(0); })
      Button('Worker wake').id('wake').onClick(() => { this.output = bridge.report(1); })
      Button('Close').id('close').onClick(() => { this.output = bridge.report(2); })
      Button('Cancel root').id('cancel').onClick(() => { this.output = bridge.report(3); })
      Button('Callback failure').id('failure').onClick(() => { this.output = bridge.report(4); })
    }.width('100%').height('100%').padding(24)
  }
}
