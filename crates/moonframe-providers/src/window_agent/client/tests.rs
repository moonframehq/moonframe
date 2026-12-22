#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::window_agent::client::{
        Error, LayoutDiagnosis, OfferMode, OutcomeStatus, PublicChoice, Rect, choice, inspect,
    },
    serde_json::{Value, json},
    std::cell::RefCell,
};

fn base_description(edit_site: Option<Value>) -> Value {
    let mut requests = vec![
        json!({"method":"describe"}),
        json!({"method":"status"}),
        json!({"method":"picked"}),
        json!({"method":"query","owner":"string","action":"string","id":"string"}),
        json!({"method":"explain","owner":"string","action":"string","id":"string","revision":"string"}),
    ];
    let mut desc = json!({
        "version": 1,
        "scope": "picked_owner",
        "action_permission": "read",
        "inspection_enabled": true,
        "requests": requests,
    });
    if let Some(site) = edit_site {
        let method = site["method"].as_str().unwrap();
        if method == "propose_site" {
            requests.push(json!({
                "method": "propose_site",
                "owner": "string",
                "action": "string",
                "id": "string",
                "revision": "string",
                "change": "string"
            }));
        } else {
            requests.push(json!({
                "method": "propose_site_undo",
                "owner": "string",
                "action": "string",
                "id": "string",
                "revision": "string"
            }));
        }
        requests.push(json!({"method":"outcome","proposal":"string","revision":"string"}));
        desc["requests"] = json!(requests);
        desc["edit_site"] = site;
        desc["outcome"] = json!({
            "states": ["queued", "denied", "written", "loaded", "conflict", "superseded", "load_failed"],
            "confirmation": "Verify site, choice and intent after reload."
        });
    }
    desc
}

#[test]
fn ambiguous_or_incomplete_intent_tables_have_no_winner() {
    let site = json!({"choices":["one","two"],"intents":{"one":"Same","two":"SAME"}});
    assert_eq!(choice(&site, "same"), Err(Error::Ambiguous));
    let site = json!({"choices":["one","two"],"intents":{"one":"Same"}});
    assert_eq!(choice(&site, "same"), Err(Error::Invalid("intent")));
}

#[test]
fn inspection_distinguishes_hidden_visible_missing_and_unknown_without_proposing() {
    let cases = [
        (
            json!({"version":1,"observed":{},"declared":{"layout":{"feature":"file_size","width":239,"minimum":240,"shown":false,"input":"prop","comparison":"<"}}}),
            LayoutDiagnosis::Hidden {
                feature: "file_size".into(),
                width: 239.0,
                minimum: 240.0,
                input: Some("prop".into()),
                comparison: Some("<".into()),
            },
        ),
        (
            json!({"version":1,"observed":{},"declared":{"layout":{"feature":"file_size","width":280,"minimum":240,"shown":true,"input":"prop","comparison":">="}}}),
            LayoutDiagnosis::Visible {
                feature: "file_size".into(),
                width: 280.0,
                minimum: 240.0,
                input: Some("prop".into()),
                comparison: Some(">=".into()),
            },
        ),
        (
            json!({"version":1,"observed":{},"declared":{}}),
            LayoutDiagnosis::MissingValue,
        ),
        (
            json!({"version":1,"observed":{},"declared":{"layout":{"feature":"file_size"}}}),
            LayoutDiagnosis::Unknown,
        ),
    ];

    for (explanation, expected) in cases {
        let proposed = RefCell::new(0usize);
        let inspection = inspect(|req| match req["method"].as_str().unwrap() {
            "describe" => base_description(None),
            "status" => json!({"state":"ready","revision":"rev1","current":true}),
            "picked" => json!({
                "owner":"explorer#files","revision":"rev1","permission":"read",
                "item":{"action":"explorer.select","id":"/sample/main.rs","ambiguous":false}
            }),
            "explain" => explanation.clone(),
            "propose_site" | "propose_site_undo" => {
                *proposed.borrow_mut() += 1;
                json!({"error":{"code":"unexpected"}})
            },
            other => panic!("unexpected method {other}"),
        })
        .unwrap();
        assert_eq!(inspection.layout_diagnosis(), expected);
        assert_eq!(inspection.edit_offer().unwrap(), None);
        assert_eq!(*proposed.borrow(), 0);
    }
}

#[test]
fn two_phase_propose_choice_handles_rejection_approval_post_reload_verify_and_undo() {
    let apply_site = json!({
        "method": "propose_site",
        "mode": "apply",
        "field": "threshold",
        "site": "file_size",
        "choices": ["c1", "c2"],
        "intents": {
            "c1": "Show file sizes from 220 points",
            "c2": "Show file sizes from 232 points"
        }
    });

    // Phase 1: inspect -> see hidden size & offers -> propose c2 -> user rejects.
    let state = RefCell::new("queued");
    let mut exchange = |req: Value| match req["method"].as_str().unwrap() {
        "describe" => base_description(Some(apply_site.clone())),
        "status" => json!({"state":"ready","revision":"rev1","current":true}),
        "picked" => json!({
            "owner":"explorer#files","revision":"rev1","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/main.rs","ambiguous":false}
        }),
        "explain" if req["revision"] == "rev1" => json!({
            "version":1,"observed":{},"declared":{"layout":{
                "feature":"file_size","width":239,"minimum":240,"shown":false,"input":"prop"
            }}
        }),
        "explain" if req["revision"] == "rev2" => json!({
            "version":1,"observed":{},"declared":{"layout":{
                "feature":"file_size","width":239,"minimum":232,"shown":true,"input":"prop"
            }}
        }),
        "propose_site" => {
            assert_eq!(req["change"], "c2");
            json!({"proposed":true,"proposal":"p1","revision":"rev1"})
        },
        "query" => json!({
            "owner":"explorer#files","revision":"rev2","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/main.rs","ambiguous":false}
        }),
        "outcome" => match *state.borrow() {
            "queued" => json!({
                "proposal":"p1","revision":"rev1","state":"queued","written":false,
                "draw":"unobserved","presentation":"unsupported","loaded_revision":null
            }),
            "denied" => json!({
                "proposal":"p1","revision":"rev1","state":"denied","written":false,
                "draw":"unobserved","presentation":"unsupported","loaded_revision":null
            }),
            "loaded" => json!({
                "proposal":"p1","revision":"rev1","state":"loaded","written":true,
                "draw":"observed","presentation":"unsupported","loaded_revision":"rev2",
                "confirmation":{
                    "site":"file_size","change":"c2","intent":"Show file sizes from 232 points"
                }
            }),
            other => panic!("unexpected state {other}"),
        },
        other => panic!("unexpected method {other}"),
    };

    let inspection = inspect(&mut exchange).unwrap();
    let offer = inspection.edit_offer().unwrap().unwrap();
    assert_eq!(offer.mode, OfferMode::Apply);
    assert_eq!(offer.choices, vec![
        PublicChoice {
            key: "c1".into(),
            intent: "Show file sizes from 220 points".into(),
        },
        PublicChoice {
            key: "c2".into(),
            intent: "Show file sizes from 232 points".into(),
        },
    ]);

    assert_eq!(
        inspection
            .propose_choice("unknown", &mut exchange)
            .unwrap_err(),
        Error::NoMatch
    );
    let proposal = inspection.propose_choice("c2", &mut exchange).unwrap();
    assert!(matches!(
        proposal.check_outcome(&mut exchange).unwrap(),
        OutcomeStatus::Pending(_)
    ));
    *state.borrow_mut() = "denied";
    assert!(matches!(
        proposal.check_outcome(&mut exchange).unwrap(),
        OutcomeStatus::Rejected(_)
    ));

    // Phase 2: fresh proposal -> approved -> loaded -> post-reload explain verified.
    *state.borrow_mut() = "loaded";
    let fresh = inspection.propose_choice("c2", &mut exchange).unwrap();
    let OutcomeStatus::Loaded(verified) = fresh.check_outcome(&mut exchange).unwrap() else {
        panic!("expected loaded verification");
    };
    assert_eq!(verified.loaded_revision().unwrap(), "rev2");
    assert_eq!(verified.layout_diagnosis(), LayoutDiagnosis::Visible {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 232.0,
        input: Some("prop".into()),
        comparison: None,
    });

    // Phase 3: fresh undo inspection -> propose_undo -> verified back to hidden.
    let undo_site = json!({
        "method": "propose_site_undo",
        "mode": "undo",
        "field": "threshold",
        "site": "file_size"
    });
    let mut undo_exchange = |req: Value| match req["method"].as_str().unwrap() {
        "describe" => base_description(Some(undo_site.clone())),
        "status" => json!({"state":"ready","revision":"rev3","current":true}),
        "picked" => json!({
            "owner":"explorer#files","revision":"rev3","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/docs/notes.txt","ambiguous":false}
        }),
        "explain" if req["revision"] == "rev3" => json!({
            "version":1,"observed":{},"declared":{"layout":{
                "feature":"file_size","width":239,"minimum":232,"shown":true,"input":"prop"
            }}
        }),
        "explain" if req["revision"] == "rev4" => json!({
            "version":1,"observed":{},"declared":{"layout":{
                "feature":"file_size","width":239,"minimum":240,"shown":false,"input":"prop"
            }}
        }),
        "propose_site_undo" => json!({"proposed":true,"proposal":"p2","revision":"rev3"}),
        "query" => json!({
            "owner":"explorer#files","revision":"rev4","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/docs/notes.txt","ambiguous":false}
        }),
        "outcome" => json!({
            "proposal":"p2","revision":"rev3","state":"loaded","written":true,
            "draw":"observed","presentation":"unsupported","loaded_revision":"rev4"
        }),
        other => panic!("unexpected method {other}"),
    };
    let undo_inspection = inspect(&mut undo_exchange).unwrap();
    assert_eq!(
        undo_inspection.edit_offer().unwrap().unwrap().mode,
        OfferMode::Undo
    );
    let undo_prop = undo_inspection.propose_undo(&mut undo_exchange).unwrap();
    let OutcomeStatus::Loaded(restored) = undo_prop.check_outcome(&mut undo_exchange).unwrap()
    else {
        panic!("expected restored verification");
    };
    assert_eq!(restored.loaded_revision().unwrap(), "rev4");
    assert_eq!(restored.layout_diagnosis(), LayoutDiagnosis::Hidden {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 240.0,
        input: Some("prop".into()),
        comparison: None,
    });
}

#[test]
fn causal_summary_parses_v2_fields_and_preserves_v1_compatibility() {
    let v1_explain = json!({
        "version": 1,
        "observed": {},
        "declared": {
            "layout": {
                "feature": "file_size", "width": 239, "minimum": 240, "shown": false
            }
        },
        "unknown": ["winning_style", "allocated_bounds", "presentation"]
    });
    let v1 = inspect(|req| match req["method"].as_str().unwrap() {
        "describe" => base_description(None),
        "status" => json!({"state":"ready","revision":"r1","current":true}),
        "picked" => json!({
            "owner":"explorer#files","revision":"r1","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/main.rs","ambiguous":false}
        }),
        "explain" => v1_explain.clone(),
        other => panic!("unexpected {other}"),
    })
    .unwrap();
    let v1_causal = v1.causal_summary();
    assert_eq!(v1_causal.version, 1);
    assert!(v1_causal.allocated_bounds.is_none());
    assert!(v1_causal.winning_style.is_none());
    assert!(v1_causal.cause.is_none());
    assert!(v1_causal.is_unknown("allocated_bounds"));
    assert!(v1_causal.is_unknown("presentation"));

    let v2_explain = json!({
        "version": 2,
        "owner": "explorer#files",
        "revision": "r2",
        "observed": {
            "allocated_bounds": {
                "renderer": "rune",
                "bounds": {"x": 0, "y": 140, "width": 239, "height": 24},
                "visible": {"x": 0, "y": 140, "width": 180, "height": 24},
                "clipped": true,
                "clipped_edges": ["right"],
                "visible_fraction": 0.75,
                "occluded": false,
                "label_clipped": true,
                "focused": false
            },
            "winning_style": {
                "part": "row",
                "classes": ["tree-row", "tree-selected"],
                "classes_omitted": false,
                "states": {"selected": true, "focus": false, "disabled": false},
                "hover_rules": [{"tier": "mod", "selector": ".tree-row:hover"}],
                "winners": {
                    "background": {
                        "property": "background",
                        "tier": "mod",
                        "selector": ".tree-selected",
                        "value": "accent/15",
                        "inherited": false
                    }
                }
            },
            "cause": {
                "owner": "explorer#files",
                "revision": "r2",
                "current": true,
                "draw_cause_kind": "update",
                "draw_cause": "update",
                "history_recorded": true,
                "ancestry": [
                    {"kind": "update", "succeeded": true},
                    {"kind": "draw", "cause_kind": "update", "cause": "update", "succeeded": true}
                ],
                "provider_inputs": [
                    {"key": "files", "request": 1, "generation": 1}
                ]
            }
        },
        "declared": {
            "layout": {
                "feature": "file_size", "width": 239, "minimum": 240, "shown": false,
                "input": "prop", "comparison": "<"
            }
        },
        "unknown": ["hover_state", "presentation"]
    });
    let v2 = inspect(|req| match req["method"].as_str().unwrap() {
        "describe" => base_description(None),
        "status" => json!({"state":"ready","revision":"r2","current":true}),
        "picked" => json!({
            "owner":"explorer#files","revision":"r2","permission":"read",
            "item":{"action":"explorer.select","id":"/sample/main.rs","ambiguous":false}
        }),
        "explain" => v2_explain.clone(),
        other => panic!("unexpected {other}"),
    })
    .unwrap();
    assert_eq!(v2.layout_diagnosis(), LayoutDiagnosis::Hidden {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 240.0,
        input: Some("prop".into()),
        comparison: Some("<".into()),
    });
    let summary = v2.causal_summary();
    assert_eq!(summary.version, 2);
    assert_eq!(summary.is_clipped(), Some(true));
    let bounds = summary.allocated_bounds.as_ref().unwrap();
    assert_eq!(bounds.renderer.as_deref(), Some("rune"));
    assert_eq!(bounds.bounds, Rect {
        x: 0.0,
        y: 140.0,
        width: 239.0,
        height: 24.0
    });
    assert_eq!(bounds.clipped_edges, vec!["right"]);
    assert_eq!(bounds.label_clipped, Some(true));
    assert_eq!(bounds.focused, Some(false));
    let style = summary.winning_style.as_ref().unwrap();
    assert_eq!(style.part.as_deref(), Some("row"));
    assert_eq!(style.classes, vec!["tree-row", "tree-selected"]);
    assert!(style.has_hover_rules);
    assert_eq!(style.winners.len(), 1);
    assert_eq!(style.winners[0].selector, ".tree-selected");
    let cause = summary.cause.as_ref().unwrap();
    assert_eq!(cause.draw_cause_kind.as_deref(), Some("update"));
    assert!(cause.history_recorded);
    assert_eq!(cause.ancestry.len(), 2);
    assert_eq!(cause.provider_inputs, vec!["files"]);
    assert!(summary.is_unknown("hover_state"));
    assert!(summary.is_unknown("presentation"));
    assert!(!summary.is_unknown("allocated_bounds"));
}
