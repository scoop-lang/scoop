  @StorageProp('scoopConfigurationRevision') @Watch('publishConfiguration') configurationRevision: number = 0;
  reduced: boolean = false;
  reducedChanged = (value: boolean): void => {
    this.reduced = value;
    this.publishConfiguration();
  };
  avoidChanged = (): void => { this.publishConfiguration(); };
  publishConfiguration(): void {
    if (this.closed) { return; }
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    const config = AppStorage.get<Configuration>('scoopConfiguration') ?? context.config;
    const scale = this.getUIContext().vp2px(1);
    const language = config.language ?? i18n.System.getSystemLanguage();
    let top = 0;
    let left = 0;
    let bottom = 0;
    let right = 0;
    if (this.hostWindow && this.surfaceWidth > 0 && this.surfaceHeight > 0) {
      for (const type of [window.AvoidAreaType.TYPE_SYSTEM, window.AvoidAreaType.TYPE_CUTOUT,
        window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR]) {
        const area = this.hostWindow.getWindowAvoidArea(type);
        const props = this.hostWindow.getWindowProperties().windowRect;
        const localX = this.x - props.left;
        const localY = this.y - props.top;
        if (area.topRect.width > 0 && area.topRect.height > 0) {
          top = Math.max(top, Math.min(this.surfaceHeight, area.topRect.top + area.topRect.height - localY));
        }
        if (area.bottomRect.width > 0 && area.bottomRect.height > 0) {
          bottom = Math.max(bottom, Math.min(this.surfaceHeight, localY + this.surfaceHeight - area.bottomRect.top));
        }
        if (area.leftRect.width > 0 && area.leftRect.height > 0) {
          left = Math.max(left, Math.min(this.surfaceWidth, area.leftRect.left + area.leftRect.width - localX));
        }
        if (area.rightRect.width > 0 && area.rightRect.height > 0) {
          right = Math.max(right, Math.min(this.surfaceWidth, localX + this.surfaceWidth - area.rightRect.left));
        }
      }
    }
    bridge.configuration(config.fontSizeScale ?? 1, config.colorMode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK,
      this.reduced, i18n.isRTL(language), language, top / scale, left / scale, bottom / scale, right / scale);
  }
