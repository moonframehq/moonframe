//! Synthetic, interleaved replay of the live workspace load stages.
#![allow(clippy::unwrap_used)]
use {
    crate::{Component, vm},
    std::{cell::Cell, fs, path::Path, time::Duration},
};

thread_local! {
    static BASELINE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn baseline() -> bool {
    BASELINE.get()
}

pub(crate) fn compare(run: impl Fn(&Path) -> ([Duration; 3], Vec<Component>)) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let components = root.join("components");
    fs::create_dir(&components).unwrap();
    fs::write(root.join("style.luau"), "return style {}").unwrap();
    fs::write(
        root.join("main.luau"),
        "local item = use 'c000'\nreturn mod { view = function() return item {} end }",
    )
    .unwrap();
    let count = 248;
    let mut bytes = 0;
    for i in 0..count {
        let mut text = if i % 2 == 0 {
            format!("local child = use 'c{:03}'\n", i + 1)
        } else {
            String::new()
        };
        text.push_str("local labels = {\n");
        for j in 0..200 {
            text.push_str(&format!("    ['key{j:03}'] = 'value {i:03}-{j:03}',\n"));
        }
        text.push_str(&format!("}}\nreturn component {{ title='Row {i}', styles={{['.row{i}']={{radius=4}}}}, build=function() return ui.text(labels.key001) end }}"));
        bytes += text.len();
        fs::write(components.join(format!("c{i:03}.luau")), text).unwrap();
    }
    println!(
        "{count} files, {bytes} bytes, parallelism {:?}",
        std::thread::available_parallelism()
    );
    let mut expected = None;
    for warm in [false, true] {
        let mut samples = [Vec::new(), Vec::new()];
        for round in 0..=21 {
            for index in [round % 2, 1 - round % 2] {
                BASELINE.set(index == 0);
                if !warm {
                    vm::clear_compiled_cache();
                }
                let (times, entries) = run(root);
                assert_eq!(entries.len(), count);
                assert!(entries.iter().all(|entry| entry.preview.is_ok()));
                assert_eq!(expected.get_or_insert_with(|| entries.clone()), &entries);
                if round > 0 {
                    samples[index].push(times);
                }
            }
        }
        for (name, samples) in ["baseline", "optimized"].into_iter().zip(samples) {
            print!("{name} warm={warm} p50 ms");
            for (i, stage) in ["sources", "catalogue", "reload"].iter().enumerate() {
                let mut values: Vec<_> = samples.iter().map(|times| times[i]).collect();
                values.sort_unstable();
                print!(
                    " {stage}={:.3}",
                    values[values.len() / 2].as_secs_f64() * 1000.
                );
            }
            println!();
        }
    }
    BASELINE.set(false);
}
