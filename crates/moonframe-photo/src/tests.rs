use {
    super::*,
    film::Stock,
    image::{Rgb, RgbImage, Rgba, RgbaImage},
    moonframe_providers::{Event, Natives, Providers},
    std::{
        fs,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

fn chart(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 127])
    })
}

#[test]
fn film_responses_are_distinct_and_grain_is_repeatable() {
    let source = chart(33, 33);
    let recipe = Recipe::default();
    let input = image::Rgb32FImage::from_fn(33, 33, |x, y| {
        Rgb(source
            .get_pixel(x, y)
            .0
            .map(|v| process::linear(v as f32 / 255.)))
    });
    let render = |r| {
        process::encode(
            &process::render(&input, r, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
            film::Space::Srgb,
        )
    };
    let print = render(recipe);
    assert_eq!(print, render(recipe));
    assert_ne!(print, source);
    for other in [
        Recipe {
            stock: Stock::Velvia,
            ..recipe
        },
        Recipe { grain: 0, ..recipe },
        Recipe {
            exposure: 1.,
            ..recipe
        },
        Recipe {
            paper: film::Paper::Crystal,
            ..recipe
        },
        Recipe {
            tungsten: true,
            ..recipe
        },
        Recipe { push: 1., ..recipe },
        Recipe { seed: 42, ..recipe },
        Recipe {
            diffusion: 80,
            halo: 100,
            ..recipe
        },
    ] {
        assert_ne!(print, render(other));
    }
    let mono = render(Recipe {
        stock: Stock::TriX,
        ..recipe
    });
    assert!(mono.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
    assert!(
        Recipe {
            exposure: f32::NAN,
            ..recipe
        }
        .validate()
        .is_err()
    );
    assert!(
        Recipe {
            grain: 101,
            ..recipe
        }
        .validate()
        .is_err()
    );
}

#[test]
fn ignores_extensions_and_flattens_transparency() {
    let temp = tempfile::tempdir().unwrap();
    // A photo's path must be its real one, and macOS and Windows name the temporary folder differently.
    let root = temp.path().canonicalize().unwrap();
    let p = root.join("a.png");
    fs::write(&p, b"invalid").unwrap();
    assert!(files::open(&p).is_err());
    RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 0]))
        .save(&p)
        .unwrap();
    assert_eq!(files::open(&p).unwrap().get_pixel(0, 0).0, [255; 3]);
    // EXIF orientation 6 (90 degrees clockwise), in a little-endian JPEG APP1.
    let jpg = root.join("b.jpg");
    chart(8, 12).save(&jpg).unwrap();
    let mut bytes = fs::read(&jpg).unwrap();
    let exif = b"\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    bytes.splice(2..2, exif.iter().copied());
    fs::write(&jpg, bytes).unwrap();
    assert_eq!(files::open(&jpg).unwrap().dimensions(), (12, 8));
}

#[test]
fn private_worker_requires_window_tokens_and_grants_and_never_overwrites() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let folder = root.join("providers/photo");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("provider.toml"),
        "kind = \"native\"\nstart = \"on-demand\"\n",
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let mut natives = Natives::new();
    let cache = root.join("images");
    let images = cache.clone();
    natives.insert(
        "photo".into(),
        Arc::new(move || native(images.clone(), images.with_file_name("state"))),
    );
    let mut workers = Providers::start_with(
        temp.path().into(),
        temp.path().join("build"),
        Arc::new(move |event| {
            if !matches!(event, Event::State { .. }) {
                let _ = tx.send(event);
            }
        }),
        natives,
    );
    let watch = from_json(&json!({"action":"watch"})).unwrap();
    workers.send("photo", OWNER, watch.clone()).unwrap();
    workers
        .send_for("photo", "film-lab#shown/child", 1, watch)
        .unwrap();
    let mut send = |window, msg| {
        workers
            .send_for("photo", OWNER, window, from_json(&msg).unwrap())
            .unwrap();
        loop {
            let Event::Sent {
                to, origin, msg, ..
            } = rx.recv_timeout(Duration::from_secs(10)).unwrap()
            else {
                panic!("expected private reply")
            };
            assert_eq!(origin, Some(window));
            assert_eq!(to, OWNER);
            let answer = to_json(&msg);
            if answer.get("job").is_some() && answer.as_object().unwrap().len() == 1 {
                continue;
            }
            break answer;
        }
    };
    let source = root.join("input.png");
    let input = chart(1250, 55);
    input.save(&source).unwrap();
    let original = fs::read(&source).unwrap();
    let out = root.join("out.png");
    let open = json!({"action":"panel","kind":"open"});
    let token = send(1, open.clone())["token"].clone();
    let request = json!({"action":"open","path":source,"token":token});
    assert!(send(1, request.clone())["problem"].is_string());

    assert!(send(1, request)["problem"].is_string());
    let token = send(1, open)["token"].clone();
    assert!(authorize_picker(
        1,
        moonframe_core::PickKind::Open,
        &from_json(&json!({"token":token,"paths":[source]})).unwrap()
    ));
    let request = json!({"action":"open","path":source,"token":token});
    assert!(send(2, request.clone())["problem"].is_string());
    let opened = send(1, request);
    let preview = Path::new(opened["photo"]["preview"].as_str().unwrap());
    assert_eq!(image::image_dimensions(preview).unwrap().0, 1100);
    assert_eq!(send(2, json!({"action":"watch"}))["empty"], true);
    let recipe = Recipe {
        stock: Stock::TriX,
        exposure: 0.4,
        ..Recipe::default()
    };
    let draft = send(1, json!({"action":"develop","recipe":recipe,"draft":true}));
    let reduced = draft["photo"]["preview"].as_str().unwrap();
    assert_eq!(image::image_dimensions(reduced).unwrap().0, 480);
    let full = send(1, json!({"action":"watch"}));
    assert_eq!(
        image::image_dimensions(full["photo"]["preview"].as_str().unwrap())
            .unwrap()
            .0,
        1100
    );
    assert!(send(1, json!({"action":"develop","recipe":recipe}))["photo"].is_object());
    assert!(!Path::new(reduced).exists());
    for (target, grant, success) in [
        (&source, true, false),
        (&out, false, false),
        (&out, true, true),
        (&out, false, false),
    ] {
        let token = send(1, json!({"action":"panel","kind":"save"}))["token"].clone();
        if grant {
            assert!(authorize_picker(
                1,
                moonframe_core::PickKind::Save,
                &from_json(&json!({"token":token,"path":target})).unwrap()
            ));
        }
        let answer = send(1, json!({"action":"save","path":target,"token":token}));
        assert_eq!(answer["started"] == true, success);
        if success {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                assert!(Instant::now() < deadline);
                let progress = send(1, json!({"action":"watch"}));
                if progress["job"]["done"] == true {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(
        image::open(&out).unwrap().into_rgb8(),
        process::encode(
            &process::render(
                &files::decode(&original, &source).unwrap(),
                recipe,
                &std::sync::atomic::AtomicBool::new(false)
            )
            .unwrap(),
            film::Space::Srgb
        )
    );
    let token = send(2, json!({"action":"panel","kind":"open"}))["token"].clone();
    assert!(authorize_picker(
        2,
        moonframe_core::PickKind::Open,
        &from_json(&json!({"token":token,"paths":[source]})).unwrap()
    ));
    let other = send(2, json!({"action":"open","path":source,"token":token}));
    let second = Path::new(other["photo"]["preview"].as_str().unwrap());
    let latest = send(1, json!({"action":"watch"}));
    let first = Path::new(latest["photo"]["preview"].as_str().unwrap());
    assert!(first.exists() && second.exists());
    workers
        .send_for("photo", "", 1, Data::map([("closed", Data::Bool(true))]))
        .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while first.exists() && Instant::now() < until {
        std::thread::yield_now();
    }
    assert!(!first.exists());
    assert!(second.exists());
    workers
        .send_for(
            "photo",
            OWNER,
            2,
            from_json(&json!({"action":"watch"})).unwrap(),
        )
        .unwrap();
    let Event::Sent { origin, msg, .. } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("missing watch")
    };
    assert_eq!(origin, Some(2));
    assert_eq!(to_json(&msg)["photo"]["preview"], other["photo"]["preview"]);
    workers
        .send_for("photo", "", 2, Data::map([("closed", Data::Bool(true))]))
        .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while fs::read_dir(&cache).unwrap().count() != 0 && Instant::now() < until {
        std::thread::yield_now();
    }
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
}

#[test]
#[ignore = "manual CPU benchmark, run with --ignored --nocapture"]
fn benchmark_preview() {
    let temp = tempfile::tempdir().unwrap();
    for width in [480, 1100] {
        let source = chart(width, width * 9 / 16);
        let linear = image::Rgb32FImage::from_fn(source.width(), source.height(), |x, y| {
            Rgb(source
                .get_pixel(x, y)
                .0
                .map(|v| process::linear(v as f32 / 255.)))
        });
        let mut times = vec![];
        for n in 0..32 {
            let start = Instant::now();
            let recipe = Recipe {
                contrast: n,
                ..Recipe::default()
            };
            let result = process::encode(
                &process::render(&linear, recipe, &std::sync::atomic::AtomicBool::new(false))
                    .unwrap(),
                film::Space::Srgb,
            );
            let render = start.elapsed();
            let file = files::preview(temp.path(), &result).unwrap();
            times.push((render, start.elapsed()));
            drop(file);
        }
        times.sort();
        eprintln!("{width}px render median {:?}", times[16].0);
        times.sort_by_key(|t| t.1);
        eprintln!(
            "{width}px render + JPEG cache p50 {:?}, p95 {:?}",
            times[16].1, times[30].1
        );
    }
}

#[test]
fn linear_preview_and_development_keep_the_neutral_axis() {
    use image::Rgb32FImage;
    let patch = Rgb32FImage::from_pixel(113, 79, Rgb([0., 0.18, 1.]));
    let reduced = project::fit(&patch, 42);
    for p in reduced.pixels() {
        assert_eq!(p[0], 0.);
        assert!((p[1] - 0.18).abs() < 0.00001);
        assert_eq!(p[2], 1.);
    }
    let ramp = Rgb32FImage::from_fn(33, 1, |x, _| Rgb([process::linear(x as f32 / 32.); 3]));
    for stock in [Stock::Portra, Stock::Velvia, Stock::TriX] {
        let recipe = Recipe {
            grain: 0,
            stock,
            ..Default::default()
        };
        let linear =
            process::render(&ramp, recipe, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        let image = process::encode(&linear, film::Space::Srgb);
        let reference = match stock {
            Stock::Portra => [0, 4, 36, 82, 133, 177, 211, 237, 254],
            Stock::Velvia => [0, 4, 44, 87, 131, 173, 209, 235, 255],
            Stock::TriX => [0, 14, 49, 89, 130, 169, 203, 232, 255],
        };
        for (pixel, expected) in image.pixels().step_by(4).zip(reference) {
            assert!(pixel[1].abs_diff(expected) <= 2);
        }
        assert!(linear.iter().all(|v| v.is_finite()));
        assert!(
            image
                .pixels()
                .zip(image.pixels().skip(1))
                .all(|(a, b)| a[1] <= b[1])
        );
    }
}
