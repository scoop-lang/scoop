#ifdef __EMSCRIPTEN__
#include <GLES3/gl3.h>
#include <emscripten/html5.h>
#endif

extern int addition(int);
int answer(int value) {
#ifdef __EMSCRIPTEN__
    // Keep a WebGL 2 entry point reachable without requiring a DOM in Node.
    if (emscripten_webgl_get_current_context())
        return glGetStringi(GL_EXTENSIONS, 0) != 0;
#endif
    return addition(value);
}
