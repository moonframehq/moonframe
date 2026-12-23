//! Cost of verifying the worker result on the workspace thread. Keep each
//! release run separate. The watcher never joins a thread in production.
use {
    crate::{AppLayer, Roots, Workspace, workspace::load::tests::SHELL_SOURCE},
    std::{fs, path::Path, thread, time::Instant},
};

#[test]
#[ignore = "release stage timings with full watcher preparation"]
fn measure_catalogue_recheck() {
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join("main.luau"), SHELL_SOURCE).unwrap();
    let roots = Roots::bundled(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app"),
        vec![],
        AppLayer {
            path: project.path().into(),
            keep: vec![],
        },
    );
    let mut ws =
        Workspace::open_for_window(roots, false, None, [("messaging".into(), true)].into());
    let original = ws.components().to_vec();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    for run in 0..16 {
        let mut marks = Vec::with_capacity(8);
        let start = Instant::now();
        let loader = ws.shell_loader();
        let registered = Instant::now();
        let ready = thread::spawn(move || loader.prepare_catalogue().unwrap())
            .join()
            .unwrap();
        let apply = Instant::now();
        let reused = ws.reload_using(
            |ws| ready.take_if_current(ws),
            |stage| marks.push((stage, Instant::now())),
        );
        let end = Instant::now();
        assert!(reused);
        assert_eq!(ws.components(), original);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        print!(
            "recheck,{run},{},registration={},prepare={},apply={},total={}",
            original.len(),
            (registered - start).as_nanos(),
            (apply - registered).as_nanos(),
            (end - apply).as_nanos(),
            (end - registered).as_nanos(),
        );
        let mut last = apply;
        for (stage, time) in marks {
            print!(",{stage}={}", (time - last).as_nanos());
            last = time;
        }
        println!(",return={}", (end - last).as_nanos());
    }
}
