import counter from 'libscoop_bridge.so';

@Entry
@Component
struct Index {
  @State count: number = 0;
  @State error: string = '';

  aboutToAppear(): void {
    try {
      this.count = counter.value();
    } catch (cause) {
      this.error = (cause as Error).message;
    }
  }

  build() {
    Column({ space: 24 }) {
      Text('Scoop on HarmonyOS').fontSize(24)
      if (this.error.length > 0) {
        Text(this.error).id('scoop-error').fontColor(Color.Red)
      } else {
        Text(this.count.toString()).id('scoop-count').fontSize(56)
        Button('Increment').id('scoop-increment').onClick(() => {
          try {
            this.count = counter.increment();
          } catch (cause) {
            this.error = (cause as Error).message;
          }
        })
      }
    }
    .width('100%').height('100%').justifyContent(FlexAlign.Center).padding(24)
  }
}
