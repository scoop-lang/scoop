import { UIAbility } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { BusinessError } from '@kit.BasicServicesKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import probe from 'libentry.so';

export default class EntryAbility extends UIAbility {
  onWindowStageCreate(windowStage: window.WindowStage): void {
    try {
      windowStage.loadContent('pages/Index', (error: BusinessError) => {
        if (error.code !== 0) {
          hilog.error(0x0001, 'ScoopProbe', 'loadContent failed: %{public}s', error.message);
        }
      });
    } catch (error) {
      const failure = error as BusinessError;
      hilog.error(0x0001, 'ScoopProbe', 'loadContent threw: %{public}s', failure.message);
    }
  }

  onForeground(): void {
    probe.resume();
  }

  onBackground(): void {
    probe.pause();
  }
}
