use std::path::PathBuf;

const GUMBO_SOURCES: &[&str] = &[
    "attribute.c",
    "char_ref.c",
    "char_ref_gperf.c",
    "error.c",
    "parser.c",
    "string_buffer.c",
    "string_piece.c",
    "tag.c",
    "tokenizer.c",
    "utf8.c",
    "util.c",
    "vector.c",
];

const LITEHTML_SOURCES: &[&str] = &[
    "background.cpp",
    "codepoint.cpp",
    "control_text_layout.cpp",
    "css_borders.cpp",
    "css_grid.cpp",
    "css_length.cpp",
    "css_parser.cpp",
    "css_properties.cpp",
    "css_selector.cpp",
    "css_tokenizer.cpp",
    "document.cpp",
    "document_container.cpp",
    "el_anchor.cpp",
    "el_base.cpp",
    "el_before_after.cpp",
    "el_body.cpp",
    "el_break.cpp",
    "el_button.cpp",
    "el_cdata.cpp",
    "el_comment.cpp",
    "el_div.cpp",
    "el_font.cpp",
    "el_form.cpp",
    "el_image.cpp",
    "el_input.cpp",
    "el_label.cpp",
    "el_link.cpp",
    "el_optgroup.cpp",
    "el_option.cpp",
    "el_para.cpp",
    "el_script.cpp",
    "el_select.cpp",
    "el_space.cpp",
    "el_style.cpp",
    "el_svg.cpp",
    "el_table.cpp",
    "el_td.cpp",
    "el_text.cpp",
    "el_textarea.cpp",
    "el_title.cpp",
    "el_tr.cpp",
    "element.cpp",
    "encodings.cpp",
    "flex_item.cpp",
    "flex_line.cpp",
    "formatting_context.cpp",
    "gradient.cpp",
    "grid_placement.cpp",
    "grid_sizing.cpp",
    "html.cpp",
    "html_microsyntaxes.cpp",
    "html_tag.cpp",
    "iterators.cpp",
    "line_box.cpp",
    "mask.cpp",
    "media_query.cpp",
    "num_cvt.cpp",
    "render_block.cpp",
    "render_block_context.cpp",
    "render_flex.cpp",
    "render_grid.cpp",
    "render_image.cpp",
    "render_inline_context.cpp",
    "render_item.cpp",
    "render_multicol.cpp",
    "render_table.cpp",
    "render_text.cpp",
    "string_id.cpp",
    "strtod.cpp",
    "style.cpp",
    "stylesheet.cpp",
    "svg_paint.cpp",
    "table.cpp",
    "url.cpp",
    "url_path.cpp",
    "utf8_strings.cpp",
    "web_color.cpp",
];

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let litehtml_root = manifest_dir.join("third_party/litehtml");
    let gumbo_src = litehtml_root.join("src/gumbo/src");
    let litehtml_src = litehtml_root.join("src");
    let litehtml_inc = litehtml_root.join("include");
    let litehtml_priv = litehtml_inc.join("litehtml");
    let cpp_dir = manifest_dir.join("cpp");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let is_msvc = target_env == "msvc";

    println!("cargo:rerun-if-changed=cpp/bridge.h");
    println!("cargo:rerun-if-changed=cpp/bridge.cpp");
    println!("cargo:rerun-if-changed=third_party/litehtml/include");
    println!("cargo:rerun-if-changed=third_party/litehtml/src");

    // 1. Build vendored litehtml (C++17) + narrow C++ FFI bridge first so
    //    `libmoonframe_litehtml` precedes `libmoonframe_gumbo` on GNU ld link lines.
    let mut lh = cc::Build::new();
    lh.cpp(true)
        .include(&litehtml_inc)
        .include(&litehtml_priv)
        .include(&litehtml_src)
        .include(&gumbo_src)
        .include(&cpp_dir)
        .warnings(false);
    if is_msvc {
        lh.flag("/std:c++17")
            .flag("/permissive-")
            .flag("/utf-8")
            .flag("/EHsc");
    } else {
        lh.std("c++17").flag("-fexceptions");
    }
    for file in LITEHTML_SOURCES {
        lh.file(litehtml_src.join(file));
    }
    lh.file(cpp_dir.join("bridge.cpp"));
    lh.compile("moonframe_litehtml");

    // 2. Build vendored gumbo (C99).
    let mut gumbo = cc::Build::new();
    gumbo.include(&gumbo_src).warnings(false);
    if is_msvc {
        gumbo
            .include(litehtml_root.join("src/gumbo/visualc/include"))
            .flag("/wd4244")
            .flag("/wd4267");
    } else {
        gumbo.std("c99");
    }
    for file in GUMBO_SOURCES {
        gumbo.file(gumbo_src.join(file));
    }
    gumbo.compile("moonframe_gumbo");
}
