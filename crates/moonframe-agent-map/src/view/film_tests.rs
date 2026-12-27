#![allow(clippy::unwrap_used)]

use {
    super::*,
    crate::board::Board,
    gpui_kit::{black, white},
};

fn board() -> Board {
    Board::read(
        r#"{"from":0,"at":86400000,"links":[],"agents":[
            {"id":"one","title":"Tidy <the> index","project":"secret & plans","app":"Pi","host":"attic","runs":[[1000,60000]]},
            {"id":"two","parent":"one","title":"Read the links","project":"secret & plans","app":"Pi","host":"attic","runs":[[20000,-1]]}
        ]}"#,
    )
    .unwrap()
}

fn film(board: Board, speed: f64, names: bool) -> Film {
    let mut stage = Stage {
        board: Arc::new(board),
        speed,
        nameless: !names,
        ..Stage::default()
    };
    stage.color();
    Film {
        stage,
        ink: Ink {
            background: black(),
            foreground: white(),
            muted: white().opacity(0.6),
            dark: true,
        },
        font: families("Helvetica"),
        renderer: SvgRenderer::new(Arc::new(())),
        widths: HashMap::new(),
        next: 0,
        moving: (seconds(speed) * RATE as f64).round() as usize,
    }
}

#[test]
fn it_is_never_longer_than_can_be_shared() {
    for speed in [0.1, 1.0, 2.0, 4.0, 5.0, 10.0, 50.0] {
        let film = film(board(), speed, true);
        let lasts = film.frames() as f64 / film.rate() as f64;
        assert!(lasts <= LONGEST, "{lasts} s at {speed}");
        let usual = time::PLAY / speed + HELD;
        assert!(
            usual > LONGEST || (lasts - usual).abs() < 0.02,
            "{lasts} s at {speed}"
        );
    }
}

#[test]
fn it_goes_from_the_first_day_to_now_and_names_only_when_asked() {
    for names in [true, false] {
        let mut film = film(board(), 10.0, names);
        let frames = film.frames();
        let all: Vec<String> = std::iter::from_fn(|| film.picture()).collect();
        assert_eq!(all.len(), frames);
        assert!(all[0].contains("0 working"));
        assert!(all[frames - 1].contains("1 working"));
        let says = |text: &str| all.iter().any(|picture| picture.contains(text));
        assert_eq!(says("Read the links"), names);
        assert_eq!(says("secret &amp; plans"), names);
        assert_eq!(says("Tidy &lt;the&gt; index"), names);
    }
}

#[test]
fn a_picture_has_the_size_of_the_film() {
    let mut film = film(board(), 10.0, true);
    let picture = film.picture().unwrap();
    let (width, height) = film.size();
    let pixels = draw(&picture, film.size(), &film.renderer()).unwrap();
    assert_eq!(pixels.len(), width * height * 4);
    assert!(
        pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > 200),
        "the clock"
    );
}
