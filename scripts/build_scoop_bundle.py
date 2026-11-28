"""Build and install the standalone application packager without LLVM."""

from build_external_command import main

if __name__ == "__main__":
    main("scoop-bundle", __doc__)
