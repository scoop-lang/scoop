#include "graphics.h"
#include "include/core/SkRSXform.h"
#include <algorithm>

struct SGSprite {
  SGRect source;
  SGTransform transform;
};

extern "C" {
SGImage *scoop_graphics_image_retain(SGImage *source) {
  try {
    return new SGImage(*source);
  } catch (...) {
    return nullptr;
  }
}

int32_t scoop_graphics_atlas_limit(SGCanvas *canvas) {
  return canvas->context
             ? std::min(1024, canvas->context->maxRenderTargetSize())
             : 1024;
}

int32_t scoop_graphics_draw_sprites(SGCanvas *canvas, SGImage *image,
                                    const SGSprite *sprites, int64_t count,
                                    bool linear, double opacity) {
  try {
    if (!sg_compatible(canvas, image->context))
      return -1;
    std::vector<SkRSXform> transforms;
    std::vector<SkRect> sources;
    transforms.reserve(count);
    sources.reserve(count);
    for (int64_t i = 0; i < count; ++i) {
      const auto &t = sprites[i].transform;
      transforms.push_back(SkRSXform::Make(t.a, t.b, t.tx, t.ty));
      sources.push_back(sg_rect(sprites[i].source));
    }
    SkPaint paint;
    paint.setAlphaf(opacity);
    canvas->canvas->drawAtlas(
        image->image.get(), transforms, sources, {}, SkBlendMode::kSrcOver,
        SkSamplingOptions(linear ? SkFilterMode::kLinear
                                 : SkFilterMode::kNearest),
        nullptr, &paint);
    return 1;
  } catch (...) {
    return 0;
  }
}

// All nine blits use integer nearest sampling into a transparent, unscaled
// page.
int32_t scoop_graphics_pack_region(SGCanvas *canvas, SGImage *image,
                                   SGRect source, int32_t x, int32_t y,
                                   bool gutter) {
  try {
    if (!sg_compatible(canvas, image->context))
      return -1;
    const auto src = sg_rect(source);
    auto copy = [&](SkRect from, float dx, float dy) {
      auto dest = SkRect::MakeXYWH(dx, dy, from.width(), from.height());
      canvas->canvas->drawImageRect(image->image, from, dest,
                                    SkSamplingOptions(), nullptr,
                                    SkCanvas::kStrict_SrcRectConstraint);
    };
    copy(src, x, y);
    if (gutter) {
      const float sx[] = {src.left(), src.left(), src.right() - 1};
      const float sy[] = {src.top(), src.top(), src.bottom() - 1};
      const float w[] = {1, src.width(), 1}, h[] = {1, src.height(), 1};
      const float dx[] = {float(x - 1), float(x), x + src.width()};
      const float dy[] = {float(y - 1), float(y), y + src.height()};
      for (int row = 0; row < 3; ++row)
        for (int col = 0; col < 3; ++col)
          if (row != 1 || col != 1)
            copy(SkRect::MakeXYWH(sx[col], sy[row], w[col], h[row]), dx[col],
                 dy[row]);
    }
    return 1;
  } catch (...) {
    return 0;
  }
}
}
