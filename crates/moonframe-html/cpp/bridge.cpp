#include "bridge.h"

#include <litehtml.h>
#include <litehtml/render_item.h>

#include <algorithm>
#include <cmath>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

namespace {

constexpr float kPi = 3.14159265358979323846f;

MmColor to_mm_color(const litehtml::web_color& c) {
    return MmColor{c.red, c.green, c.blue, c.alpha};
}

MmRect to_mm_rect(const litehtml::position& p) {
    return MmRect{
        p.x.value(),
        p.y.value(),
        p.width.value(),
        p.height.value(),
    };
}

MmCorners to_mm_corners(const litehtml::border_radiuses& r) {
    return MmCorners{
        std::min(r.top_left_x.value(), r.top_left_y.value()),
        std::min(r.top_right_x.value(), r.top_right_y.value()),
        std::min(r.bottom_right_x.value(), r.bottom_right_y.value()),
        std::min(r.bottom_left_x.value(), r.bottom_left_y.value()),
    };
}

uint8_t to_mm_border_style(litehtml::border_style s) {
    switch (s) {
        case litehtml::border_style_none:
            return 0;
        case litehtml::border_style_hidden:
            return 1;
        case litehtml::border_style_dotted:
            return 2;
        case litehtml::border_style_dashed:
            return 3;
        case litehtml::border_style_solid:
        case litehtml::border_style_groove:
        case litehtml::border_style_ridge:
        case litehtml::border_style_inset:
        case litehtml::border_style_outset:
            return 4;
        case litehtml::border_style_double:
            return 5;
        default:
            return 0;
    }
}

MmBorderSide to_mm_border_side(const litehtml::border& b) {
    return MmBorderSide{
        b.width.value(),
        to_mm_border_style(b.style),
        to_mm_color(b.color),
    };
}

uint8_t to_decoration_flags(int line) {
    uint8_t flags = 0;
    if ((line & litehtml::text_decoration_line_underline) != 0) {
        flags |= 1u;
    }
    if ((line & litehtml::text_decoration_line_line_through) != 0) {
        flags |= 2u;
    }
    if ((line & litehtml::text_decoration_line_overline) != 0) {
        flags |= 4u;
    }
    return flags;
}

constexpr size_t kMaxClipDepth = 64;

class ClipGuard {
  public:
    ClipGuard(const MmHostCallbacks& cb, const litehtml::clipping* clip) : cb_(cb) {
        if (!clip || !cb_.emit_push_clip || !cb_.emit_pop_clip) {
            return;
        }
        std::vector<const litehtml::clipping*> chain;
        for (const auto* cur = clip; cur != nullptr && chain.size() < kMaxClipDepth; cur = cur->parent()) {
            chain.push_back(cur);
        }
        // Apply outermost clip first.
        for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
            const auto* node = *it;
            MmRect rect = to_mm_rect(node->pos());
            if (!node->clips_x()) {
                rect.x = -1e6f;
                rect.width = 2e6f;
            }
            if (!node->clips_y()) {
                rect.y = -1e6f;
                rect.height = 2e6f;
            }
            cb_.emit_push_clip(cb_.user_data, rect, to_mm_corners(node->radius()));
            ++depth_;
        }
    }

    ~ClipGuard() {
        for (size_t i = 0; i < depth_; ++i) {
            cb_.emit_pop_clip(cb_.user_data);
        }
    }

  private:
    const MmHostCallbacks& cb_;
    size_t depth_ = 0;
};

class MmContainer final : public litehtml::document_container {
  public:
    MmContainer(MmViewport vp, MmHostCallbacks cb)
        : viewport_w_(vp.width),
          viewport_h_(vp.height),
          default_font_size_(vp.default_font_size),
          default_font_family_(
              vp.default_font_family && vp.default_font_family_len > 0
                  ? std::string(vp.default_font_family, vp.default_font_family_len)
                  : std::string("Helvetica")
          ),
          dark_mode_(vp.dark_mode != 0),
          cb_(cb) {}

    void set_callbacks(MmHostCallbacks cb) { cb_ = cb; }

    void set_viewport(float width, float height, bool dark_mode) {
        viewport_w_ = width;
        viewport_h_ = height;
        dark_mode_ = dark_mode;
    }

    litehtml::uint_ptr create_font(
        const litehtml::font_description& descr,
        const litehtml::document* /*doc*/,
        litehtml::font_metrics* fm
    ) override {
        MmFontMetrics m{};
        uint64_t id = 0;
        if (cb_.create_font) {
            const uint8_t italic = descr.style != litehtml::font_style_normal ? 1u : 0u;
            id = cb_.create_font(
                cb_.user_data,
                descr.family.data(),
                descr.family.size(),
                descr.size.value(),
                descr.weight,
                italic,
                to_decoration_flags(descr.decoration_line),
                to_mm_color(descr.decoration_color),
                &m
            );
        }
        if (fm) {
            const float sz = descr.size.value();
            fm->font_size = litehtml::pixel_t(sz);
            fm->height = litehtml::pixel_t(m.height > 0.0f ? m.height : sz * 1.2f);
            fm->ascent = litehtml::pixel_t(m.ascent > 0.0f ? m.ascent : sz * 0.85f);
            fm->descent = litehtml::pixel_t(m.descent > 0.0f ? m.descent : sz * 0.25f);
            fm->x_height = litehtml::pixel_t(m.x_height > 0.0f ? m.x_height : sz * 0.5f);
            fm->ch_width = litehtml::pixel_t(m.ch_width > 0.0f ? m.ch_width : sz * 0.55f);
            fm->line_height = litehtml::pixel_t(m.line_height > 0.0f ? m.line_height : fm->height.value());
            fm->draw_spaces = true;
            fm->sub_shift = litehtml::pixel_t(sz * 0.2f);
            fm->super_shift = litehtml::pixel_t(sz * 0.35f);
        }
        return static_cast<litehtml::uint_ptr>(id);
    }

    void delete_font(litehtml::uint_ptr /*hFont*/) override {}

    litehtml::pixel_t text_width(const char* text, litehtml::uint_ptr hFont) override {
        if (!text || !*text || !cb_.text_width) {
            return litehtml::pixel_t(0.0f);
        }
        const size_t len = std::strlen(text);
        return litehtml::pixel_t(
            cb_.text_width(cb_.user_data, static_cast<uint64_t>(hFont), text, len)
        );
    }

    void draw_text(
        litehtml::uint_ptr /*hdc*/,
        const char* text,
        const litehtml::draw_text_opt& opt
    ) override {
        if (!text || !*text || !cb_.emit_text) {
            return;
        }
        ClipGuard guard(cb_, opt.clip);
        const uint8_t rtl =
            opt.direction.has_value() && *opt.direction == litehtml::css_direction_rtl ? 1u : 0u;
        cb_.emit_text(
            cb_.user_data,
            static_cast<uint64_t>(opt.font),
            to_mm_rect(opt.pos),
            to_mm_color(opt.color),
            rtl,
            text,
            std::strlen(text)
        );
    }

    litehtml::pixel_t pt_to_px(float pt) const override {
        return litehtml::pixel_t(pt * 96.0f / 72.0f);
    }

    litehtml::pixel_t get_default_font_size() const override {
        return litehtml::pixel_t(default_font_size_);
    }

    const char* get_default_font_name() const override {
        return default_font_family_.c_str();
    }

    void draw_list_marker(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::list_marker& marker,
        const litehtml::clipping* clip
    ) override {
        ClipGuard guard(cb_, clip);
        if (marker.image_id.has_value() && *marker.image_id != 0 && cb_.emit_image) {
            const MmRect rect = to_mm_rect(marker.pos);
            cb_.emit_image(
                cb_.user_data,
                static_cast<uint64_t>(*marker.image_id),
                rect,
                rect,
                MmCorners{0, 0, 0, 0}
            );
            return;
        }
        const MmRect rect = to_mm_rect(marker.pos);
        const MmColor color = to_mm_color(marker.color);
        switch (marker.marker_type) {
            case litehtml::list_style_type_disc: {
                const float r = std::min(rect.width, rect.height) * 0.5f;
                if (cb_.emit_solid_rect) {
                    cb_.emit_solid_rect(cb_.user_data, rect, color, MmCorners{r, r, r, r}, 0);
                }
                break;
            }
            case litehtml::list_style_type_circle: {
                const float r = std::min(rect.width, rect.height) * 0.5f;
                if (cb_.emit_borders) {
                    MmBorderSide side{1.0f, 4, color};
                    MmBorders borders{side, side, side, side, MmCorners{r, r, r, r}};
                    cb_.emit_borders(cb_.user_data, rect, borders);
                }
                break;
            }
            case litehtml::list_style_type_square: {
                if (cb_.emit_solid_rect) {
                    cb_.emit_solid_rect(cb_.user_data, rect, color, MmCorners{0, 0, 0, 0}, 0);
                }
                break;
            }
            default:
                break;
        }
    }

    litehtml::uint_ptr load_image(
        const std::string& src,
        const std::string& /*baseurl*/,
        bool /*redraw_on_ready*/
    ) override {
        if (!cb_.load_image || src.empty()) {
            return 0;
        }
        const MmImageInfo info = cb_.load_image(cb_.user_data, src.data(), src.size());
        return static_cast<litehtml::uint_ptr>(info.id);
    }

    void get_image_size(litehtml::uint_ptr image_id, litehtml::size& sz) override {
        sz = {};
        if (image_id == 0 || !cb_.get_image_size) {
            return;
        }
        float w = 0.0f;
        float h = 0.0f;
        cb_.get_image_size(cb_.user_data, static_cast<uint64_t>(image_id), &w, &h);
        sz.width = litehtml::pixel_t(w);
        sz.height = litehtml::pixel_t(h);
    }

    void draw_image(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::background_layer& layer,
        litehtml::uint_ptr image_id,
        const litehtml::clipping* clip
    ) override {
        if (image_id == 0 || !cb_.emit_image) {
            return;
        }
        ClipGuard guard(cb_, clip);
        cb_.emit_image(
            cb_.user_data,
            static_cast<uint64_t>(image_id),
            to_mm_rect(layer.origin_box),
            to_mm_rect(layer.clip_box),
            to_mm_corners(layer.border_radius)
        );
    }

    void draw_solid_fill(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::background_layer& layer,
        const litehtml::web_color& color,
        const litehtml::clipping* clip
    ) override {
        if (color.alpha == 0 || !cb_.emit_solid_rect) {
            return;
        }
        ClipGuard guard(cb_, clip);
        cb_.emit_solid_rect(
            cb_.user_data,
            to_mm_rect(layer.border_box),
            to_mm_color(color),
            to_mm_corners(layer.border_radius),
            layer.is_root ? 1u : 0u
        );
    }

    void draw_linear_gradient(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::background_layer& layer,
        const litehtml::background_layer::linear_gradient& gradient,
        const litehtml::clipping* clip
    ) override {
        if (gradient.color_points.empty()) {
            return;
        }
        ClipGuard guard(cb_, clip);
        if (gradient.color_points.size() == 1 || !cb_.emit_linear_gradient) {
            if (cb_.emit_solid_rect) {
                cb_.emit_solid_rect(
                    cb_.user_data,
                    to_mm_rect(layer.border_box),
                    to_mm_color(gradient.color_points.front().color),
                    to_mm_corners(layer.border_radius),
                    layer.is_root ? 1u : 0u
                );
            }
            return;
        }
        const float dx = gradient.end.x - gradient.start.x;
        const float dy = gradient.end.y - gradient.start.y;
        // CSS linear-gradient angle: 0deg = bottom-to-top, 90deg = left-to-right, 180deg = top-to-bottom.
        float angle_deg = std::atan2(dx, -dy) * (180.0f / kPi);
        if (angle_deg < 0.0f) {
            angle_deg += 360.0f;
        }
        std::vector<MmGradientStop> stops;
        stops.reserve(gradient.color_points.size());
        for (const auto& pt : gradient.color_points) {
            stops.push_back(MmGradientStop{pt.offset, to_mm_color(pt.color)});
        }
        cb_.emit_linear_gradient(
            cb_.user_data,
            to_mm_rect(layer.border_box),
            to_mm_corners(layer.border_radius),
            angle_deg,
            stops.data(),
            stops.size()
        );
    }

    void draw_radial_gradient(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::background_layer& layer,
        const litehtml::background_layer::radial_gradient& gradient,
        const litehtml::clipping* clip
    ) override {
        if (gradient.color_points.empty() || !cb_.emit_solid_rect) {
            return;
        }
        ClipGuard guard(cb_, clip);
        cb_.emit_solid_rect(
            cb_.user_data,
            to_mm_rect(layer.border_box),
            to_mm_color(gradient.color_points.front().color),
            to_mm_corners(layer.border_radius),
            layer.is_root ? 1u : 0u
        );
    }

    void draw_conic_gradient(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::background_layer& layer,
        const litehtml::background_layer::conic_gradient& gradient,
        const litehtml::clipping* clip
    ) override {
        if (gradient.color_points.empty() || !cb_.emit_solid_rect) {
            return;
        }
        ClipGuard guard(cb_, clip);
        cb_.emit_solid_rect(
            cb_.user_data,
            to_mm_rect(layer.border_box),
            to_mm_color(gradient.color_points.front().color),
            to_mm_corners(layer.border_radius),
            layer.is_root ? 1u : 0u
        );
    }

    void draw_borders(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::borders& borders,
        const litehtml::position& draw_pos,
        bool /*root*/,
        const litehtml::clipping* clip
    ) override {
        if (!borders.is_visible() || !cb_.emit_borders) {
            return;
        }
        ClipGuard guard(cb_, clip);
        MmBorders out{
            to_mm_border_side(borders.top),
            to_mm_border_side(borders.right),
            to_mm_border_side(borders.bottom),
            to_mm_border_side(borders.left),
            to_mm_corners(borders.radius),
        };
        cb_.emit_borders(cb_.user_data, to_mm_rect(draw_pos), out);
    }

    void draw_box_shadow(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::position& box,
        const litehtml::border_radiuses& radius,
        const litehtml::shadow_paint& shadow,
        const litehtml::clipping* clip
    ) override {
        if (shadow.color.alpha == 0 || !cb_.emit_box_shadow) {
            return;
        }
        ClipGuard guard(cb_, clip);
        cb_.emit_box_shadow(
            cb_.user_data,
            to_mm_rect(box),
            to_mm_corners(radius),
            shadow.x.value(),
            shadow.y.value(),
            shadow.blur.value(),
            shadow.spread.value(),
            to_mm_color(shadow.color),
            shadow.inset ? 1u : 0u
        );
    }

    void push_opacity(litehtml::uint_ptr /*hdc*/, float opacity) override {
        if (cb_.emit_push_opacity) {
            cb_.emit_push_opacity(cb_.user_data, opacity);
        }
    }

    void pop_opacity(litehtml::uint_ptr /*hdc*/) override {
        if (cb_.emit_pop_opacity) {
            cb_.emit_pop_opacity(cb_.user_data);
        }
    }

    void draw_combobox_marker(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::position& /*pos*/,
        const litehtml::web_color& /*color*/,
        const litehtml::clipping* /*clip*/
    ) override {}

    void draw_checkbox_marker(
        litehtml::uint_ptr /*hdc*/,
        const litehtml::position& /*pos*/,
        const litehtml::web_color& /*color*/,
        const litehtml::clipping* /*clip*/
    ) override {}

    void set_caption(const char* /*caption*/) override {}
    void set_base_url(const char* /*base_url*/) override {}
    void link(
        const std::shared_ptr<litehtml::document>& /*doc*/,
        const litehtml::element::ptr& /*el*/
    ) override {}
    void on_anchor_click(const char* /*url*/, const litehtml::element::ptr& /*el*/) override {}
    void on_mouse_event(
        const litehtml::element::ptr& /*el*/,
        litehtml::mouse_event /*event*/
    ) override {}
    void set_cursor(const char* /*cursor*/) override {}

    void transform_text(std::string& text, litehtml::text_transform tt) override {
        if (text.empty() || tt == litehtml::text_transform_none || !cb_.transform_text) {
            return;
        }
        uint8_t kind = 0;
        switch (tt) {
            case litehtml::text_transform_capitalize:
                kind = 1;
                break;
            case litehtml::text_transform_uppercase:
                kind = 2;
                break;
            case litehtml::text_transform_lowercase:
                kind = 3;
                break;
            default:
                return;
        }
        std::string buf(text.size() * 2 + 16, '\0');
        size_t needed = cb_.transform_text(
            cb_.user_data, kind, text.data(), text.size(), buf.data(), buf.size()
        );
        if (needed > buf.size()) {
            buf.resize(needed);
            needed = cb_.transform_text(
                cb_.user_data, kind, text.data(), text.size(), buf.data(), buf.size()
            );
        }
        buf.resize(std::min(needed, buf.size()));
        text = std::move(buf);
    }

    // Security invariant: never fetch external stylesheets.
    void import_css(
        std::string& text,
        const std::string& /*url*/,
        std::string& /*baseurl*/
    ) override {
        text.clear();
    }

    void get_viewport(litehtml::position& viewport) const override {
        viewport.x = litehtml::pixel_t(0.0f);
        viewport.y = litehtml::pixel_t(0.0f);
        viewport.width = litehtml::pixel_t(viewport_w_);
        viewport.height = litehtml::pixel_t(viewport_h_);
    }

    litehtml::element::ptr create_element(
        const char* /*tag_name*/,
        const litehtml::string_map& /*attributes*/,
        const std::shared_ptr<litehtml::document>& /*doc*/
    ) override {
        return nullptr;
    }

    void get_media_features(litehtml::media_features& media) const override {
        media.type = litehtml::media_type_screen;
        media.width = litehtml::pixel_t(viewport_w_);
        media.height = litehtml::pixel_t(viewport_h_);
        media.device_width = litehtml::pixel_t(viewport_w_);
        media.device_height = litehtml::pixel_t(viewport_h_);
        media.color = 8;
        media.color_index = 0;
        media.monochrome = 0;
        media.resolution = litehtml::pixel_t(96.0f);
        media.hover = litehtml::media_hover_hover;
        media.any_hover = litehtml::media_hover_hover;
        media.pointer = litehtml::media_pointer_fine;
        media.any_pointer = litehtml::media_pointer_fine;
        media.dark_mode = dark_mode_;
    }

    void get_language(std::string& language, std::string& culture) const override {
        language = "en";
        culture = "";
    }

  private:
    float viewport_w_;
    float viewport_h_;
    float default_font_size_;
    std::string default_font_family_;
    bool dark_mode_;
    MmHostCallbacks cb_;
};

void collect_links(
    const std::shared_ptr<litehtml::render_item>& root,
    const MmHostCallbacks& cb
) {
    if (!root || !cb.emit_link) {
        return;
    }
    constexpr size_t kMaxVisitedNodes = 65536;
    std::vector<std::shared_ptr<litehtml::render_item>> stack;
    stack.push_back(root);
    size_t visited = 0;
    while (!stack.empty() && visited < kMaxVisitedNodes) {
        auto item = std::move(stack.back());
        stack.pop_back();
        if (!item) {
            continue;
        }
        ++visited;
        const auto el = item->src_el();
        if (el && el->tag() == litehtml::_a_) {
            const char* href = el->get_attr("href");
            if (href && *href) {
                const size_t len = std::strlen(href);
                bool emitted = false;
                const auto parent = item->parent();
                const litehtml::position parent_origin =
                    parent ? parent->get_placement() : litehtml::position{};
                item->for_inline_boxes([&](const litehtml::position& box, bool /*first*/, bool /*last*/) {
                    if (box.width > litehtml::pixel_t(0.0f) && box.height > litehtml::pixel_t(0.0f)) {
                        MmRect rect{
                            parent_origin.x.value() + box.x.value(),
                            parent_origin.y.value() + box.y.value(),
                            box.width.value(),
                            box.height.value(),
                        };
                        cb.emit_link(cb.user_data, rect, href, len);
                        emitted = true;
                    }
                    return true;
                });
                if (!emitted) {
                    litehtml::position box = item->get_placement();
                    box += item->get_paddings();
                    box += item->get_borders();
                    if (box.width > litehtml::pixel_t(0.0f) && box.height > litehtml::pixel_t(0.0f)) {
                        cb.emit_link(cb.user_data, to_mm_rect(box), href, len);
                    }
                }
            }
        }
        const auto& children = item->children();
        for (auto it = children.rbegin(); it != children.rend(); ++it) {
            stack.push_back(*it);
        }
    }
}

const std::shared_ptr<litehtml::css>& pre_parsed_master_css() {
    static const std::shared_ptr<litehtml::css> sheet = [] {
        auto s = std::make_shared<litehtml::css>();
        s->set_cascade_scope(litehtml::cascade_scope_user_agent);
        s->parse_css_stylesheet(std::string(litehtml::master_css), "", nullptr);
        s->sort_selectors();
        return s;
    }();
    return sheet;
}

} // namespace

struct MmLiteDoc {
    std::unique_ptr<MmContainer> container;
    litehtml::document::ptr doc;
    MmHostCallbacks callbacks;
};

extern "C" {

MmLiteDoc* mm_doc_create(
    const char* html_ptr,
    size_t html_len,
    const char* user_css_ptr,
    size_t user_css_len,
    const char* default_css_ptr,
    size_t default_css_len,
    MmViewport viewport,
    MmHostCallbacks callbacks
) {
    try {
        auto wrapper = std::make_unique<MmLiteDoc>();
        wrapper->callbacks = callbacks;
        wrapper->container = std::make_unique<MmContainer>(viewport, callbacks);
        std::string html(html_ptr ? html_ptr : "", html_ptr ? html_len : 0);
        std::shared_ptr<litehtml::css> user_sheet;
        if (user_css_ptr && user_css_len > 0) {
            user_sheet = std::make_shared<litehtml::css>();
            user_sheet->parse_css_stylesheet(
                std::string(user_css_ptr, user_css_len),
                "",
                nullptr
            );
            user_sheet->sort_selectors();
        }
        // Moonframe: defaults beneath the document's own styles join the
        // master sheet, user-agent origin, so any rule of the document wins.
        std::shared_ptr<litehtml::css> master_sheet = pre_parsed_master_css();
        if (default_css_ptr && default_css_len > 0) {
            master_sheet = std::make_shared<litehtml::css>();
            master_sheet->set_cascade_scope(litehtml::cascade_scope_user_agent);
            master_sheet->parse_css_stylesheet(std::string(litehtml::master_css), "", nullptr);
            master_sheet->parse_css_stylesheet(
                std::string(default_css_ptr, default_css_len),
                "",
                nullptr
            );
            master_sheet->sort_selectors();
        }
        wrapper->doc = litehtml::document::createFromString(
            html,
            wrapper->container.get(),
            master_sheet,
            user_sheet
        );
        if (!wrapper->doc) {
            return nullptr;
        }
        return wrapper.release();
    } catch (...) {
        return nullptr;
    }
}

void mm_doc_destroy(MmLiteDoc* doc) {
    delete doc;
}

void mm_doc_set_callbacks(MmLiteDoc* doc, MmHostCallbacks callbacks) {
    if (!doc) {
        return;
    }
    doc->callbacks = callbacks;
    if (doc->container) {
        doc->container->set_callbacks(callbacks);
    }
}

void mm_doc_set_viewport(MmLiteDoc* doc, float width, float height, uint8_t dark_mode) {
    if (!doc || !doc->container) {
        return;
    }
    doc->container->set_viewport(width, height, dark_mode != 0);
}

uint8_t mm_doc_needs_reparse_for_viewport(
    MmLiteDoc* doc,
    float width,
    float height,
    uint8_t dark_mode
) {
    if (!doc || !doc->doc || !doc->container) {
        return 1;
    }
    if (doc->doc->uses_viewport_units()) {
        return 1;
    }
    doc->container->set_viewport(width, height, dark_mode != 0);
    if (doc->doc->media_changed()) {
        return 1;
    }
    return 0;
}

void mm_doc_layout(MmLiteDoc* doc, float width, float* out_content_w, float* out_content_h) {
    if (!doc || !doc->doc) {
        if (out_content_w) *out_content_w = 0.0f;
        if (out_content_h) *out_content_h = 0.0f;
        return;
    }
    try {
        doc->doc->render(litehtml::pixel_t(width));
        if (out_content_w) {
            *out_content_w = doc->doc->width().value();
        }
        if (out_content_h) {
            *out_content_h = doc->doc->height().value();
        }
    } catch (...) {
        if (out_content_w) *out_content_w = 0.0f;
        if (out_content_h) *out_content_h = 0.0f;
    }
}

void mm_doc_draw(MmLiteDoc* doc, float viewport_w, float viewport_h) {
    if (!doc || !doc->doc) {
        return;
    }
    try {
        const float draw_w = std::max(viewport_w, doc->doc->width().value());
        const float draw_h = std::max(viewport_h, doc->doc->height().value());
        litehtml::position clip(
            litehtml::pixel_t(0.0f),
            litehtml::pixel_t(0.0f),
            litehtml::pixel_t(draw_w),
            litehtml::pixel_t(draw_h)
        );
        doc->doc->draw(0, litehtml::pixel_t(0.0f), litehtml::pixel_t(0.0f), &clip);
        collect_links(doc->doc->root_render(), doc->callbacks);
    } catch (...) {
    }
}

uint8_t mm_doc_uses_viewport_units(const MmLiteDoc* doc) {
    if (!doc || !doc->doc) {
        return 0;
    }
    return doc->doc->uses_viewport_units() ? 1u : 0u;
}

} // extern "C"
