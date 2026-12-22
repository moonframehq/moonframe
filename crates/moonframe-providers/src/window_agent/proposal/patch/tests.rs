use super::*;

const SAMPLE: &str = r#"return mod {
    styles = {
        [".row"] = { padding = { 2, 6 }, radius = 4, gap = 4 },
        [".muted"] = { color = "muted-foreground" },
    },
    view = function()
        return ui.column {
            gap = "small",
            ui.text { "Status", size = "small" },
        }
    end,
}"#;

#[test]
fn property_op_replaces_nested_table_and_scalar_values() {
    let grant = PatchGrant::new(
        PatchTarget::module("demo"),
        SAMPLE,
        PatchOp::Property {
            anchor: r#"[".row"]"#.into(),
            property: "padding".into(),
            value: "{ 4, 10 }".into(),
        },
        "row_padding",
        "Increase row padding",
    )
    .unwrap();
    assert!(
        grant
            .after()
            .contains(r#"[".row"] = { padding = { 4, 10 }, radius = 4, gap = 4 },"#)
    );
    let inverse = grant.inverse().unwrap();
    assert!(inverse.is_undo());
    assert_eq!(inverse.after(), SAMPLE);
}

#[test]
fn property_op_inserts_new_property_when_absent() {
    let grant = PatchGrant::new(
        PatchTarget::module("demo"),
        SAMPLE,
        PatchOp::Property {
            anchor: r#"ui.text { "Status""#.into(),
            property: "weight".into(),
            value: r#""semibold""#.into(),
        },
        "status_weight",
        "Make status label semibold",
    )
    .unwrap();
    assert!(
        grant
            .after()
            .contains(r#"ui.text { "Status", size = "small", weight = "semibold" },"#)
    );
}

#[test]
fn anchor_and_span_ops_reject_ambiguous_missing_and_noop_edits() {
    assert_eq!(
        PatchGrant::new(
            PatchTarget::module("demo"),
            SAMPLE,
            PatchOp::Anchor {
                anchor: "small".into(),
                replacement: "normal".into(),
            },
            "gap",
            "Ambiguous anchor",
        )
        .unwrap_err(),
        CaptureError::Denied
    );
    assert_eq!(
        PatchGrant::new(
            PatchTarget::component("card"),
            SAMPLE,
            PatchOp::Anchor {
                anchor: "nonexistent".into(),
                replacement: "x".into(),
            },
            "gap",
            "Missing anchor",
        )
        .unwrap_err(),
        CaptureError::Missing
    );
    let start = SAMPLE.find(r#"gap = "small""#).unwrap();
    let grant = PatchGrant::new(
        PatchTarget::module("demo"),
        SAMPLE,
        PatchOp::Span {
            range: start..start + r#"gap = "small""#.len(),
            replacement: r#"gap = "normal""#.into(),
        },
        "layout_gap",
        "Widen column gap",
    )
    .unwrap();
    assert!(grant.after().contains(r#"gap = "normal""#));
    assert_eq!(grant.publish_owner(), "demo");
    assert_eq!(
        PatchTarget::component("card").publish_owner(),
        "component:card"
    );
}

#[test]
fn property_op_edits_enclosing_table_not_nested_child_table() {
    let src = r#"return mod {
    view = function()
        return ui.row { key = "target", gap = 4, ui.row { gap = 2 } }
    end,
}"#;
    let grant = PatchGrant::new(
        PatchTarget::module("demo"),
        src,
        PatchOp::Property {
            anchor: r#"key = "target""#.into(),
            property: "gap".into(),
            value: "8".into(),
        },
        "target_gap",
        "Widen outer row gap",
    )
    .unwrap();
    assert!(
        grant
            .after()
            .contains(r#"return ui.row { key = "target", gap = 8, ui.row { gap = 2 } }"#),
        "unexpected patch:\n{}",
        grant.after()
    );
    let inverse = grant.inverse().unwrap();
    assert_eq!(inverse.after(), src);

    // Trailing closing brace from an outer multi-line table must not block edits.
    let closed_outer = "return mod {\n    view = function() return ui.row { gap = 4 } end }";
    let outer_grant = PatchGrant::new(
        PatchTarget::module("demo"),
        closed_outer,
        PatchOp::Property {
            anchor: "ui.row {".into(),
            property: "gap".into(),
            value: "8".into(),
        },
        "row_gap",
        "Widen row gap",
    )
    .unwrap();
    assert_eq!(
        outer_grant.after(),
        "return mod {\n    view = function() return ui.row { gap = 8 } end }"
    );
}

#[test]
fn property_op_handles_luau_long_strings_and_inline_block_comments() {
    let cases = [
        (
            r#"return mod { view = function() return ui.text { [[a--b]], size = "small" } end }"#,
            r#"return mod { view = function() return ui.text { [[a--b]], size = "large" } end }"#,
        ),
        (
            r#"return mod { view = function() return ui.text { [=[a } -- size = "x"]=], size = "small" } end }"#,
            r#"return mod { view = function() return ui.text { [=[a } -- size = "x"]=], size = "large" } end }"#,
        ),
        (
            r#"return mod { view = function() return ui.text { --[[note } size = "x"]] size = "small" } end }"#,
            r#"return mod { view = function() return ui.text { --[[note } size = "x"]] size = "large" } end }"#,
        ),
        (
            r#"return mod { view = function() return ui.text { size = "small" } end } -- }"#,
            r#"return mod { view = function() return ui.text { size = "large" } end } -- }"#,
        ),
    ];
    for (before, expected) in cases {
        let grant = PatchGrant::new(
            PatchTarget::module("demo"),
            before,
            PatchOp::Property {
                anchor: "ui.text {".into(),
                property: "size".into(),
                value: r#""large""#.into(),
            },
            "text_size",
            "Increase text size",
        )
        .unwrap();
        assert_eq!(grant.after(), expected);
        assert_eq!(grant.inverse().unwrap().after(), before);
    }

    // Inline block comments inside an expression must not truncate the replaced value.
    let expr =
        r#"return mod { view = function() return ui.row { gap = 4 --[[spacing]] + 2 } end }"#;
    let expr_grant = PatchGrant::new(
        PatchTarget::module("demo"),
        expr,
        PatchOp::Property {
            anchor: "ui.row {".into(),
            property: "gap".into(),
            value: "8".into(),
        },
        "row_gap",
        "Set row gap to 8",
    )
    .unwrap();
    assert_eq!(
        expr_grant.after(),
        r#"return mod { view = function() return ui.row { gap = 8 } end }"#
    );
}

#[test]
fn refuses_shell_and_invalid_targets() {
    for bad in ["shell", "", "../escape", "a:b"] {
        assert_eq!(
            PatchGrant::new(
                PatchTarget::module(bad),
                SAMPLE,
                PatchOp::Anchor {
                    anchor: r#"gap = "small""#.into(),
                    replacement: r#"gap = "normal""#.into(),
                },
                "layout_gap",
                "Bad target",
            )
            .unwrap_err(),
            CaptureError::Denied
        );
    }
}
