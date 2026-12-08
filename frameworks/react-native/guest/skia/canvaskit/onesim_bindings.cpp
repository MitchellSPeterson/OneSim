// OneSim additions to CanvasKit: the react-native-skia native (JSI) API surface that stock
// canvaskit-wasm lacks. Free functions only (embind cannot add class functions to classes that
// canvaskit_bindings.cpp registered); all are exposed as `CanvasKit._onesim_*`.
//
// Conventions (see README comment in build.sh):
//  - optional/nullable args are emscripten::val (null/undefined = absent)
//  - rects: [l,t,r,b] array or Float32Array; matrices: 9 numbers (row-major); points: [x,y,z]
//  - colors: Float32Array [r,g,b,a] in 0..1 (like CanvasKit's Color4f), or a 32-bit SkColor number
//  - enums: a CanvasKit enum object ({value}) or a plain number
// Semantics follow react-native-skia/cpp/api (JsiSkImageFilterFactory.h etc.).

#include "include/core/SkBlendMode.h"
#include "include/core/SkCanvas.h"
#include "include/core/SkColor.h"
#include "include/core/SkData.h"
#include "include/core/SkFont.h"
#include "include/core/SkFontMgr.h"
#include "include/core/SkImage.h"
#include "include/core/SkImageFilter.h"
#include "include/core/SkMatrix.h"
#include "include/core/SkPath.h"
#include "include/core/SkPathBuilder.h"
#include "include/core/SkPathEffect.h"
#include "include/core/SkPicture.h"
#include "include/core/SkPoint3.h"
#include "include/core/SkSamplingOptions.h"
#include "include/core/SkStream.h"
#include "include/core/SkTextureCompressionType.h"
#include "include/effects/SkImageFilters.h"
#include "include/effects/SkRuntimeEffect.h"
#include "include/ports/SkFontMgr_data.h"
#include "include/utils/SkTextUtils.h"
#include "modules/canvaskit/WasmCommon.h"
#include "src/core/SkFloatBits.h"
#include "modules/skparagraph/include/Paragraph.h"
#include "modules/skparagraph/include/TypefaceFontProvider.h"
#include "modules/skresources/include/SkResources.h"
#include "modules/svg/include/SkSVGDOM.h"

#include <emscripten/bind.h>
#include <emscripten/val.h>

#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>


using emscripten::val;

namespace {

bool absent(const val& v) { return v.isNull() || v.isUndefined(); }

std::vector<float> floats(const val& v) {
    if (absent(v)) return {};
    return emscripten::convertJSArrayToNumberVector<float>(v);
}

// Enum arg: CanvasKit enum object ({value: n}), plain number, or absent -> def.
int enumInt(const val& v, int def) {
    if (absent(v)) return def;
    if (v.isNumber()) return v.as<int>();
    val inner = v["value"];
    return absent(inner) ? def : inner.as<int>();
}

template <typename T>
sk_sp<T> sp(const val& v) {
    return absent(v) ? nullptr : v.as<sk_sp<T>>();
}

bool hasRect(const val& v) { return !absent(v) && floats(v).size() >= 4; }

SkRect rectOf(const val& v) {
    auto f = floats(v);
    return f.size() >= 4 ? SkRect::MakeLTRB(f[0], f[1], f[2], f[3]) : SkRect::MakeEmpty();
}

SkImageFilters::CropRect cropOf(const val& v) {
    return hasRect(v) ? SkImageFilters::CropRect(rectOf(v)) : SkImageFilters::CropRect{};
}

SkPoint3 pt3(const val& v) {
    auto f = floats(v);
    f.resize(3, 0.f);
    return SkPoint3::Make(f[0], f[1], f[2]);
}

SkColor colorOf(const val& v) {
    if (v.isNumber()) return v.as<SkColor>();
    auto f = floats(v);
    f.resize(4, 0.f);
    return SkColor4f{f[0], f[1], f[2], f[3]}.toSkColor();
}

SkSamplingOptions sampling(const val& filterMode, const val& mipmap) {
    return SkSamplingOptions(static_cast<SkFilterMode>(enumInt(filterMode, (int)SkFilterMode::kNearest)),
                             static_cast<SkMipmapMode>(enumInt(mipmap, (int)SkMipmapMode::kNone)));
}

SkMatrix matrixOf(const val& v) {
    auto m = floats(v);
    if (m.size() < 9) return SkMatrix::I();
    return SkMatrix::MakeAll(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8]);
}

// Same int-in-float-slot convention as CanvasKit's RuntimeEffect.makeShader.
sk_sp<SkData> uniformData(const sk_sp<SkRuntimeEffect>& effect, const val& uniforms) {
    auto f = floats(uniforms);
    const size_t bytes = f.size() * sizeof(float);
    if (bytes != effect->uniformSize()) {
        // Wrong size: like stock, let shader creation fail rather than read out of bounds.
        return SkData::MakeZeroInitialized(effect->uniformSize());
    }
    for (const auto& u : effect->uniforms()) {
        using T = SkRuntimeEffect::Uniform::Type;
        if (u.type == T::kInt || u.type == T::kInt2 || u.type == T::kInt3 || u.type == T::kInt4) {
            int n = u.type == T::kInt ? 1 : u.type == T::kInt2 ? 2 : u.type == T::kInt3 ? 3 : 4;
            for (int i = 0; i < n * (int)u.count; ++i) {
                size_t slot = u.offset / sizeof(float) + i;
                f[slot] = SkBits2Float(static_cast<int>(f[slot]));
            }
        }
    }
    return SkData::MakeWithCopy(f.data(), bytes);
}

using IF = sk_sp<SkImageFilter>;

// ---- image filters (full signatures incl. cropRect) ----
IF IF_Blur(float sx, float sy, val tile, val input, val crop) {
    return SkImageFilters::Blur(sx, sy, static_cast<SkTileMode>(enumInt(tile, (int)SkTileMode::kClamp)),
                                sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_ColorFilter(sk_sp<SkColorFilter> cf, val input, val crop) {
    return SkImageFilters::ColorFilter(std::move(cf), sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_Offset(float dx, float dy, val input, val crop) {
    return SkImageFilters::Offset(dx, dy, sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_DisplacementMap(val xc, val yc, float scale, val displacement, val color, val crop) {
    return SkImageFilters::DisplacementMap(static_cast<SkColorChannel>(enumInt(xc, 0)),
                                           static_cast<SkColorChannel>(enumInt(yc, 0)), scale,
                                           sp<SkImageFilter>(displacement), sp<SkImageFilter>(color),
                                           cropOf(crop));
}
IF IF_Shader(sk_sp<SkShader> shader, val dither, val crop) {
    bool d = !absent(dither) && dither.as<bool>();
    return SkImageFilters::Shader(std::move(shader),
                                  d ? SkImageFilters::Dither::kYes : SkImageFilters::Dither::kNo,
                                  cropOf(crop));
}
IF IF_DropShadow(float dx, float dy, float sx, float sy, val color, val input, val crop) {
    return SkImageFilters::DropShadow(dx, dy, sx, sy, colorOf(color), sp<SkImageFilter>(input),
                                      cropOf(crop));
}
IF IF_DropShadowOnly(float dx, float dy, float sx, float sy, val color, val input, val crop) {
    return SkImageFilters::DropShadowOnly(dx, dy, sx, sy, colorOf(color), sp<SkImageFilter>(input),
                                          cropOf(crop));
}
IF IF_Erode(float rx, float ry, val input, val crop) {
    return SkImageFilters::Erode(rx, ry, sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_Dilate(float rx, float ry, val input, val crop) {
    return SkImageFilters::Dilate(rx, ry, sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_Blend(val mode, val background, val foreground, val crop) {
    return SkImageFilters::Blend(static_cast<SkBlendMode>(enumInt(mode, (int)SkBlendMode::kSrcOver)),
                                 sp<SkImageFilter>(background), sp<SkImageFilter>(foreground),
                                 cropOf(crop));
}
IF IF_Arithmetic(float k1, float k2, float k3, float k4, bool enforcePM, val background,
                 val foreground, val crop) {
    return SkImageFilters::Arithmetic(k1, k2, k3, k4, enforcePM, sp<SkImageFilter>(background),
                                      sp<SkImageFilter>(foreground), cropOf(crop));
}
IF IF_Crop(val rect, val tile, val input) {
    return SkImageFilters::Crop(rectOf(rect),
                                static_cast<SkTileMode>(enumInt(tile, (int)SkTileMode::kDecal)),
                                sp<SkImageFilter>(input));
}
IF IF_Empty() { return SkImageFilters::Empty(); }
IF IF_Image(sk_sp<SkImage> image, val src, val dst, val filterMode, val mipmap) {
    if (!image) return nullptr;
    SkRect s = hasRect(src) ? rectOf(src) : SkRect::Make(image->bounds());
    SkRect d = hasRect(dst) ? rectOf(dst) : s;
    return SkImageFilters::Image(std::move(image), s, d, sampling(filterMode, mipmap));
}
IF IF_Magnifier(val lens, float zoom, float inset, val filterMode, val mipmap, val input, val crop) {
    return SkImageFilters::Magnifier(rectOf(lens), zoom, inset, sampling(filterMode, mipmap),
                                     sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_MatrixConvolution(int kx, int ky, val kernel, float gain, float bias, int ox, int oy, val tile,
                        bool convolveAlpha, val input, val crop) {
    auto k = floats(kernel);
    if (kx <= 0 || ky <= 0 || k.size() < (size_t)kx * (size_t)ky) return nullptr;
    return SkImageFilters::MatrixConvolution(
            SkISize::Make(kx, ky), k.data(), gain, bias, SkIPoint::Make(ox, oy),
            static_cast<SkTileMode>(enumInt(tile, (int)SkTileMode::kClamp)), convolveAlpha,
            sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_MatrixTransform(val matrix, val filterMode, val mipmap, val input) {
    return SkImageFilters::MatrixTransform(matrixOf(matrix), sampling(filterMode, mipmap),
                                           sp<SkImageFilter>(input));
}
IF IF_Merge(val filters, val crop) {
    std::vector<IF> fs;
    if (!absent(filters)) {
        const unsigned n = filters["length"].as<unsigned>();
        for (unsigned i = 0; i < n; ++i) fs.push_back(sp<SkImageFilter>(filters[i]));
    }
    return SkImageFilters::Merge(fs.data(), (int)fs.size(), cropOf(crop));
}
IF IF_Picture(sk_sp<SkPicture> picture, val target) {
    SkRect r = hasRect(target) ? rectOf(target)
                               : (picture ? picture->cullRect() : SkRect::MakeEmpty());
    return SkImageFilters::Picture(std::move(picture), r);
}
IF IF_Tile(val src, val dst, val input) {
    return SkImageFilters::Tile(rectOf(src), rectOf(dst), sp<SkImageFilter>(input));
}

// lighting
IF IF_DistantLitDiffuse(val dir, val color, float scale, float kd, val input, val crop) {
    return SkImageFilters::DistantLitDiffuse(pt3(dir), colorOf(color), scale, kd,
                                             sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_PointLitDiffuse(val loc, val color, float scale, float kd, val input, val crop) {
    return SkImageFilters::PointLitDiffuse(pt3(loc), colorOf(color), scale, kd,
                                           sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_SpotLitDiffuse(val loc, val target, float falloff, float cutoff, val color, float scale,
                     float kd, val input, val crop) {
    return SkImageFilters::SpotLitDiffuse(pt3(loc), pt3(target), falloff, cutoff, colorOf(color),
                                          scale, kd, sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_DistantLitSpecular(val dir, val color, float scale, float ks, float shininess, val input,
                         val crop) {
    return SkImageFilters::DistantLitSpecular(pt3(dir), colorOf(color), scale, ks, shininess,
                                              sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_PointLitSpecular(val loc, val color, float scale, float ks, float shininess, val input,
                       val crop) {
    return SkImageFilters::PointLitSpecular(pt3(loc), colorOf(color), scale, ks, shininess,
                                            sp<SkImageFilter>(input), cropOf(crop));
}
IF IF_SpotLitSpecular(val loc, val target, float falloff, float cutoff, val color, float scale,
                      float ks, float shininess, val input, val crop) {
    return SkImageFilters::SpotLitSpecular(pt3(loc), pt3(target), falloff, cutoff, colorOf(color),
                                           scale, ks, shininess, sp<SkImageFilter>(input),
                                           cropOf(crop));
}

// runtime shader image filters
IF IF_RuntimeShader(sk_sp<SkRuntimeEffect> effect, val uniforms, val childName, val input) {
    if (!effect) return nullptr;
    SkRuntimeShaderBuilder builder(effect, uniformData(effect, uniforms));
    std::string name = absent(childName) ? std::string() : childName.as<std::string>();
    return SkImageFilters::RuntimeShader(builder, /*sampleRadius=*/0.f, name,
                                         sp<SkImageFilter>(input));
}
IF IF_RuntimeShaderWithChildren(sk_sp<SkRuntimeEffect> effect, val uniforms, float sampleRadius,
                                val childNames, val inputs) {
    if (!effect) return nullptr;
    const unsigned n = absent(childNames) ? 0 : childNames["length"].as<unsigned>();
    const unsigned m = absent(inputs) ? 0 : inputs["length"].as<unsigned>();
    if (n != m) return nullptr;  // native returns null on mismatch
    std::vector<std::string> names;
    std::vector<IF> ins;
    for (unsigned i = 0; i < n; ++i) {
        names.push_back(childNames[i].as<std::string>());
        ins.push_back(sp<SkImageFilter>(inputs[i]));
    }
    std::vector<std::string_view> views(names.begin(), names.end());
    SkRuntimeShaderBuilder builder(effect, uniformData(effect, uniforms));
    return SkImageFilters::RuntimeShader(builder, sampleRadius, views.data(), ins.data(), (int)n);
}

// ---- path effects ----
sk_sp<SkPathEffect> PE_Compose(sk_sp<SkPathEffect> outer, sk_sp<SkPathEffect> inner) {
    return SkPathEffect::MakeCompose(std::move(outer), std::move(inner));
}
sk_sp<SkPathEffect> PE_Sum(sk_sp<SkPathEffect> a, sk_sp<SkPathEffect> b) {
    return SkPathEffect::MakeSum(std::move(a), std::move(b));
}

// ---- paths / paragraph ----
val Path_MakeFromText(std::string text, float x, float y, SkFont& font) {
    SkPath path;
    SkTextUtils::GetPath(text.c_str(), text.size(), SkTextEncoding::kUTF8, x, y, font, &path);
    return val(path);
}

val Paragraph_getPath(skia::textlayout::Paragraph* p, int line) {
    if (!p || line < 0 || static_cast<size_t>(line) >= p->lineNumber()) return val::null();
    // Paragraph::getPath only keeps the last run of a line; build from extendedVisit like native.
    SkPathBuilder builder;
    p->extendedVisit([line, &builder](int visited,
                                      const skia::textlayout::Paragraph::ExtendedVisitorInfo* info) {
        if (visited != line || info == nullptr) return;
        struct Rec {
            SkPathBuilder* b;
            SkPoint origin;
            const SkPoint* pos;
        } rec = {&builder, info->origin, info->positions};
        info->font.getPaths(
                {info->glyphs, static_cast<size_t>(info->count)},
                [](const SkPath* src, const SkMatrix& mx, void* ctx) {
                    auto* r = static_cast<Rec*>(ctx);
                    if (src != nullptr) {
                        SkMatrix total = mx;
                        total.postTranslate(r->origin.fX + r->pos->fX, r->origin.fY + r->pos->fY);
                        r->b->addPath(*src, total);
                    }
                    r->pos += 1;
                },
                &rec);
    });
    return val(builder.detach());
}

// visitor(lineNumber, info|null); info = {font, origin:{x,y}, advance:{width,height}, glyphs:Uint16Array,
// positions:Float32Array[x,y,...], bounds:Float32Array[l,t,r,b,...], utf8Starts:Uint32Array, flags}
void Paragraph_extendedVisit(skia::textlayout::Paragraph* p, val visitor) {
    if (!p) return;
    p->extendedVisit([&visitor](int line, const skia::textlayout::Paragraph::ExtendedVisitorInfo* i) {
        if (i == nullptr) {
            visitor(line, val::null());
            return;
        }
        val o = val::object();
        o.set("font", val(SkFont(i->font)));
        val origin = val::object();
        origin.set("x", i->origin.x());
        origin.set("y", i->origin.y());
        o.set("origin", origin);
        val adv = val::object();
        adv.set("width", i->advance.width());
        adv.set("height", i->advance.height());
        o.set("advance", adv);
        std::vector<float> pos(i->count * 2), bnd(i->count * 4);
        for (int k = 0; k < i->count; ++k) {
            pos[2 * k] = i->positions[k].x();
            pos[2 * k + 1] = i->positions[k].y();
            bnd[4 * k] = i->bounds[k].fLeft;
            bnd[4 * k + 1] = i->bounds[k].fTop;
            bnd[4 * k + 2] = i->bounds[k].fRight;
            bnd[4 * k + 3] = i->bounds[k].fBottom;
        }
        o.set("glyphs", MakeTypedArray<uint16_t>(i->count, i->glyphs));
        o.set("positions", MakeTypedArray<float>(i->count * 2, pos.data()));
        o.set("bounds", MakeTypedArray<float>(i->count * 4, bnd.data()));
        o.set("utf8Starts", MakeTypedArray<uint32_t>(i->count, i->utf8Starts));
        o.set("flags", i->flags);
        visitor(line, o);
    });
}

// ---- SVG ----
class AssetProvider final : public skresources::ResourceProvider {
public:
    using Map = std::unordered_map<std::string, sk_sp<SkData>>;
    static sk_sp<AssetProvider> Make(Map m) { return sk_sp<AssetProvider>(new AssetProvider(std::move(m))); }
    // Identify resources by name only, like native.
    sk_sp<skresources::ImageAsset> loadImageAsset(const char[], const char name[],
                                                  const char[]) const override {
        auto it = fAssets.find(name);
        return it == fAssets.end() ? nullptr
                                   : skresources::MultiFrameImageAsset::Make(
                                             it->second, skresources::ImageDecodeStrategy::kPreDecode);
    }
private:
    explicit AssetProvider(Map m) : fAssets(std::move(m)) {}
    const Map fAssets;
};

sk_sp<SkData> bytesOf(const val& v) {
    if (absent(v)) return nullptr;
    auto b = emscripten::convertJSArrayToNumberVector<uint8_t>(v);
    return SkData::MakeWithCopy(b.data(), b.size());
}

sk_sp<SkSVGDOM> makeSvg(SkStream& stream, const val& fontMgr, const val& assets) {
    // Native sets no font manager unless one is given: <text> then draws nothing (SkFontMgr::RefEmpty).
    // A TypefaceFontProvider is a font manager too, but embind does not upcast between sk_sp types.
    sk_sp<SkFontMgr> fm;
    if (!absent(fontMgr)) {
        fm = fontMgr.instanceof(val::module_property("TypefaceFontProvider"))
                     ? sk_sp<SkFontMgr>(fontMgr.as<sk_sp<skia::textlayout::TypefaceFontProvider>>())
                     : fontMgr.as<sk_sp<SkFontMgr>>();
    }
    AssetProvider::Map map;
    if (!absent(assets) && assets.typeOf().as<std::string>() == "object") {
        val keys = val::global("Object").call<val>("keys", assets);
        const unsigned n = keys["length"].as<unsigned>();
        for (unsigned i = 0; i < n; ++i) {
            std::string k = keys[i].as<std::string>();
            if (auto d = bytesOf(assets[k])) map[k] = std::move(d);
        }
    }
    auto base = AssetProvider::Make(std::move(map));
    auto provider = skresources::DataURIResourceProviderProxy::Make(
            std::move(base), skresources::ImageDecodeStrategy::kPreDecode, fm);
    SkSVGDOM::Builder builder;
    if (fm) builder.setFontManager(fm);
    builder.setResourceProvider(provider);
    return builder.make(stream);
}

sk_sp<SkSVGDOM> SVG_MakeFromString(std::string svg, val fontMgr, val assets) {
    SkMemoryStream stream(svg.data(), svg.size(), /*copyData=*/false);
    return makeSvg(stream, fontMgr, assets);
}
sk_sp<SkSVGDOM> SVG_MakeFromData(val bytes, val fontMgr, val assets) {
    sk_sp<SkData> d = bytesOf(bytes);
    if (!d) return nullptr;
    SkMemoryStream stream(d);
    return makeSvg(stream, fontMgr, assets);
}

// Native drawSvg: explicit w+h -> container size; else the canvas base layer size.
void Canvas_drawSvg(SkCanvas* canvas, sk_sp<SkSVGDOM> svg, val w, val h) {
    if (!canvas || !svg) return;
    if (!absent(w) && !absent(h)) {
        svg->setContainerSize(SkSize::Make(w.as<float>(), h.as<float>()));
    } else {
        svg->setContainerSize(SkSize::Make(canvas->getBaseLayerSize()));
    }
    svg->render(canvas);
}

}  // namespace

// Embind deletes the C++ object via the smart pointer; SkSVGDOM's destructor is public.
EMSCRIPTEN_BINDINGS(OneSim) {
    using namespace emscripten;

    emscripten::class_<SkSVGDOM>("OneSimSVG")
            .smart_ptr<sk_sp<SkSVGDOM>>("sk_sp<OneSimSVG>")
            .function("width", optional_override([](SkSVGDOM& self) -> float {
                          return self.containerSize().width();
                      }))
            .function("height", optional_override([](SkSVGDOM& self) -> float {
                          return self.containerSize().height();
                      }));

#define OS_FN(name) function("_onesim_" #name, &name, allow_raw_pointers())
    OS_FN(IF_Blur);
    OS_FN(IF_ColorFilter);
    OS_FN(IF_Offset);
    OS_FN(IF_DisplacementMap);
    OS_FN(IF_Shader);
    OS_FN(IF_DropShadow);
    OS_FN(IF_DropShadowOnly);
    OS_FN(IF_Erode);
    OS_FN(IF_Dilate);
    OS_FN(IF_Blend);
    OS_FN(IF_Arithmetic);
    OS_FN(IF_Crop);
    OS_FN(IF_Empty);
    OS_FN(IF_Image);
    OS_FN(IF_Magnifier);
    OS_FN(IF_MatrixConvolution);
    OS_FN(IF_MatrixTransform);
    OS_FN(IF_Merge);
    OS_FN(IF_Picture);
    OS_FN(IF_Tile);
    OS_FN(IF_DistantLitDiffuse);
    OS_FN(IF_PointLitDiffuse);
    OS_FN(IF_SpotLitDiffuse);
    OS_FN(IF_DistantLitSpecular);
    OS_FN(IF_PointLitSpecular);
    OS_FN(IF_SpotLitSpecular);
    OS_FN(IF_RuntimeShader);
    OS_FN(IF_RuntimeShaderWithChildren);
    OS_FN(PE_Compose);
    OS_FN(PE_Sum);
    OS_FN(Path_MakeFromText);
    OS_FN(Paragraph_getPath);
    OS_FN(Paragraph_extendedVisit);
    OS_FN(SVG_MakeFromString);
    OS_FN(SVG_MakeFromData);
    OS_FN(Canvas_drawSvg);
#undef OS_FN
}
