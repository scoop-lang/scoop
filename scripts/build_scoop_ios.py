"""Build and install the macOS iOS application and Xcode project tool."""

import sys

from build_external_command import main

if __name__ == "__main__":
    if sys.platform != "darwin":
        raise SystemExit("scoop-ios requires macOS")
    main("scoop-ios", __doc__)
