int scoop_platform_operating_system(void) {
#if defined(_WIN32)
    return 2;
#elif defined(__APPLE__)
    return 0;
#elif defined(SCOOP_TARGET_OS_HMOS) || defined(__OHOS__)
    return 3;
#else
    return 1;
#endif
}

int scoop_platform_architecture(void) {
#ifdef __aarch64__
    return 0;
#else
    return 1;
#endif
}
