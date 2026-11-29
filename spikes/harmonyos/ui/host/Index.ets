import probe from 'libentry.so';

@Entry
@Component
struct Index {
  build() {
    Column() {
      XComponent({ id: 'scoop-probe', type: XComponentType.SURFACE, libraryname: 'entry' })
        .width('100%')
        .height('100%')
        .onLoad(() => {
          probe.setScale(this.getUIContext().vp2px(1));
        })
    }
    .width('100%')
    .height('100%')
  }
}
