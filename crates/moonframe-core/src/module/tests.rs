use {
    crate::{Data, component::Library, module::Module},
    std::sync::Arc,
};

#[test]
fn persistence_only_reads_touched_state_and_retries_failed_conversions() {
    let mut module = load(
        r#"return mod {
        init = function() return { n = 0 } end,
        update = function(state, msg)
            state.n += 1
            if msg == 'bad' then state.f = function() end else state.f = nil end
            if msg == 'throw' then error('after change') end
        end,
        view = function() return ui.text('') end,
    }"#,
    );
    assert!(module.state_for_save().unwrap().is_ok());
    assert!(module.state_for_save().is_none());
    module.update(&Data::from("bad")).unwrap();
    assert!(module.state_for_save().unwrap().is_err());
    assert!(module.state_for_save().unwrap().is_err());
    assert!(module.update(&Data::from("throw")).is_err());
    let inspected = module.state().unwrap();
    assert_eq!(inspected.get("n"), Some(&Data::Integer(2)));
    assert_eq!(module.state_for_save().unwrap().unwrap(), inspected);
    assert!(module.state_for_save().is_none());
}

/// Enough checks to tell apart from a module that did nothing.
const WORK: u64 = 1_000_000;

fn load(source: &str) -> Module {
    Module::load("test", source, None, false, None, &Library::default()).unwrap()
}

#[test]
fn the_work_of_init_is_read_before_the_next_call_starts_the_count_over() {
    let mut module = load(
        "return mod {
            init = function() for i = 1, 1000000 do end return {} end,
            update = function() end,
            view = function() return ui.text('') end,
        }",
    );
    assert!(module.peaks.as_ref().unwrap().seen().1 >= WORK);
    module.update(&Data::Nil).unwrap();
    assert!(module.peaks.as_ref().unwrap().seen().1 >= WORK);
}

#[test]
fn the_work_of_its_top_level_is_read_with_or_without_init() {
    for init in ["", "init = function() return {} end,"] {
        let module = load(&format!(
            "for i = 1, 1000000 do end
            return mod {{ {init} view = function() return ui.text('') end }}"
        ));
        assert!(
            module.peaks.as_ref().unwrap().seen().1 >= WORK,
            "with `{init}`"
        );
    }
}

#[test]
fn the_memory_init_keeps_is_read() {
    let module = load(
        "return mod {
            init = function()
                local kept = {}
                for i = 1, 100000 do kept[i] = i end
                return { kept = kept }
            end,
            view = function() return ui.text('') end,
        }",
    );
    assert!(module.peaks.as_ref().unwrap().seen().0 > 1024 * 1024);
}

#[test]
fn loaded_mods_share_retained_source_by_text() {
    let source = "return mod { view = function() return ui.text('shared') end }";
    let first = load(source);
    let second = load(source);
    let first = first.capture_source.unwrap();
    assert_eq!(&*first, source);
    assert!(Arc::ptr_eq(&first, &second.capture_source.unwrap()));
}
