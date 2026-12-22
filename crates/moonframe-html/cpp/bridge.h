#ifndef MOONMAIL_RENDER_BRIDGE_H
#define MOONMAIL_RENDER_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MmLiteDoc MmLiteDoc;

typedef struct MmColor {
    uint8_t r;
    uint8_t g;
    uint8_t b;
    uint8_t a;
} MmColor;

typedef struct MmRect {
    float x;
    float y;
    float width;
    float height;
} MmRect;

typedef struct MmCorners {
    float top_left;
    float top_right;
    float bottom_right;
    float bottom_left;
} MmCorners;

typedef struct MmFontMetrics {
    float height;
    float ascent;
    float descent;
    float x_height;
    float ch_width;
    float line_height;
} MmFontMetrics;

typedef struct MmImageInfo {
    uint64_t id;
    float width;
    float height;
} MmImageInfo;

typedef struct MmBorderSide {
    float width;
    uint8_t style; /* 0=none, 1=hidden, 2=dotted, 3=dashed, 4=solid, 5=double */
    MmColor color;
} MmBorderSide;

typedef struct MmBorders {
    MmBorderSide top;
    MmBorderSide right;
    MmBorderSide bottom;
    MmBorderSide left;
    MmCorners radii;
} MmBorders;

typedef struct MmGradientStop {
    float offset;
    MmColor color;
} MmGradientStop;

typedef struct MmHostCallbacks {
    void* user_data;

    /* Font creation and measurement */
    uint64_t (*create_font)(
        void* user_data,
        const char* family_ptr,
        size_t family_len,
        float size_px,
        int32_t weight,
        uint8_t italic,
        uint8_t decoration_flags,
        MmColor decoration_color,
        MmFontMetrics* out_metrics
    );
    float (*text_width)(
        void* user_data,
        uint64_t font_id,
        const char* text_ptr,
        size_t text_len
    );

    /* Text transform (1=capitalize, 2=uppercase, 3=lowercase) */
    size_t (*transform_text)(
        void* user_data,
        uint8_t transform_kind,
        const char* in_ptr,
        size_t in_len,
        char* out_ptr,
        size_t out_cap
    );

    /* Image lookup (in-memory only; return id=0 when unavailable/blocked) */
    MmImageInfo (*load_image)(
        void* user_data,
        const char* src_ptr,
        size_t src_len
    );
    void (*get_image_size)(
        void* user_data,
        uint64_t image_id,
        float* out_w,
        float* out_h
    );

    /* Display list emission during mm_doc_draw */
    void (*emit_push_clip)(void* user_data, MmRect bounds, MmCorners radii);
    void (*emit_pop_clip)(void* user_data);
    void (*emit_push_opacity)(void* user_data, float opacity);
    void (*emit_pop_opacity)(void* user_data);
    void (*emit_solid_rect)(void* user_data, MmRect bounds, MmColor color, MmCorners radii, uint8_t is_root);
    void (*emit_linear_gradient)(
        void* user_data,
        MmRect bounds,
        MmCorners radii,
        float angle_deg,
        const MmGradientStop* stops_ptr,
        size_t stops_len
    );
    void (*emit_borders)(void* user_data, MmRect bounds, MmBorders borders);
    void (*emit_box_shadow)(
        void* user_data,
        MmRect bounds,
        MmCorners radii,
        float offset_x,
        float offset_y,
        float blur,
        float spread,
        MmColor color,
        uint8_t inset
    );
    void (*emit_text)(
        void* user_data,
        uint64_t font_id,
        MmRect bounds,
        MmColor color,
        uint8_t rtl,
        const char* text_ptr,
        size_t text_len
    );
    void (*emit_image)(
        void* user_data,
        uint64_t image_id,
        MmRect dest_bounds,
        MmRect clip_bounds,
        MmCorners radii
    );
    void (*emit_link)(
        void* user_data,
        MmRect bounds,
        const char* href_ptr,
        size_t href_len
    );
} MmHostCallbacks;

typedef struct MmViewport {
    float width;
    float height;
    float default_font_size;
    const char* default_font_family;
    size_t default_font_family_len;
    uint8_t dark_mode;
} MmViewport;

MmLiteDoc* mm_doc_create(
    const char* html_ptr,
    size_t html_len,
    const char* user_css_ptr,
    size_t user_css_len,
    const char* default_css_ptr,
    size_t default_css_len,
    MmViewport viewport,
    MmHostCallbacks callbacks
);

void mm_doc_destroy(MmLiteDoc* doc);

void mm_doc_set_callbacks(MmLiteDoc* doc, MmHostCallbacks callbacks);

void mm_doc_set_viewport(MmLiteDoc* doc, float width, float height, uint8_t dark_mode);

/* Returns non-zero if media queries changed or the document uses viewport units. */
uint8_t mm_doc_needs_reparse_for_viewport(MmLiteDoc* doc, float width, float height, uint8_t dark_mode);

/* Lays out the document at `width` without re-parsing HTML/CSS. */
void mm_doc_layout(MmLiteDoc* doc, float width, float* out_content_w, float* out_content_h);

/* Emits display list commands and link hit-rects via the active callbacks. */
void mm_doc_draw(MmLiteDoc* doc, float viewport_w, float viewport_h);

uint8_t mm_doc_uses_viewport_units(const MmLiteDoc* doc);

#ifdef __cplusplus
}
#endif

#endif /* MOONMAIL_RENDER_BRIDGE_H */
