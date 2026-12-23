use super::{Picture, bare, exif, turn};

const HOME: &[u8] = b"48.8584 N, 2.2945 E";

fn has(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|found| found == part)
}

fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = super::PNG.to_vec();
    for (name, data) in chunks {
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(*name);
        out.extend(*data);
        out.extend(b"crc!");
    }
    out
}

fn jpeg(segments: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    for (marker, data) in segments {
        super::segment(&mut out, *marker, data).unwrap();
        if *marker == 0xda {
            // Data with every mark that does not end a scan.
            out.extend([1, 0xff, 0, 2, 0xff, 0xd0, 3]);
        }
    }
    out.extend([0xff, 0xd9]);
    out
}

fn webp(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut inside = b"WEBP".to_vec();
    for (name, data) in chunks {
        super::add(&mut inside, name, data).unwrap();
    }
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(inside.len()).unwrap().to_le_bytes());
    out.extend(inside);
    out
}

/// Exif from a camera: which way up, and more after it.
fn camera(turn: u8) -> Vec<u8> {
    let mut out = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
    out.extend([0x0f, 0x01, 2, 0, 4, 0, 0, 0, b'C', b'a', b'm', 0]);
    out.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, turn, 0, 0, 0]);
    out.extend([0, 0, 0, 0]);
    out.extend(HOME);
    out
}

#[test]
fn a_png_keeps_its_picture_and_says_nothing() {
    let shown: [(&[u8; 4], &[u8]); 4] = [
        (b"IHDR", b"size"),
        (b"gAMA", b"gama"),
        (b"IDAT", b"pixels"),
        (b"IEND", b""),
    ];
    let mut said = shown.to_vec();
    said.insert(1, (b"eXIf", HOME));
    said.insert(2, (b"iTXt", HOME));
    said.insert(3, (b"tEXt", HOME));
    said.insert(5, (b"prVt", HOME));
    let mut bytes = png(&said);
    bytes.extend(HOME);
    assert_eq!(bare(&bytes).unwrap(), png(&shown));
    assert_eq!(bare(&png(&shown)).unwrap(), png(&shown));
}

#[test]
fn a_jpeg_keeps_its_picture_and_which_way_up_it_is() {
    let camera = camera(6);
    let xmp = [b"http://ns.adobe.com/xap/1.0/\0", HOME].concat();
    let jfif = [b"JFIF\0\x01\x02\0\0\x48\0\x48\x01\x01".as_slice(), HOME].concat();
    let bytes = jpeg(&[
        (0xe0, &jfif),
        (0xe1, &camera),
        (0xe1, &xmp),
        (0xe2, b"ICC_PROFILE\0\x01\x01colors"),
        (0xe2, &[b"MPF\0", HOME].concat()),
        (0xed, HOME),
        (0xfe, HOME),
        (0xdb, b"table"),
        (0xc2, b"frame"),
        (0xda, b"scan"),
        (0xc4, b"table"),
        (0xda, b"scan"),
    ]);
    let bytes = [bytes.as_slice(), HOME].concat();
    let turned = exif(6);
    let kept = jpeg(&[
        (0xe0, b"JFIF\0\x01\x02\0\0\x48\0\x48\0\0"),
        (0xe1, &turned),
        (0xe2, b"ICC_PROFILE\0\x01\x01colors"),
        (0xdb, b"table"),
        (0xc2, b"frame"),
        (0xda, b"scan"),
        (0xc4, b"table"),
        (0xda, b"scan"),
    ]);
    assert_eq!(bare(&bytes).unwrap(), kept);
    assert_eq!(bare(&kept).unwrap(), kept);
    assert_eq!(turn(&turned), Some(6));
    assert_eq!(turn(&self::camera(9)), None);
}

#[test]
fn a_webp_keeps_its_picture_and_says_nothing() {
    let frame = |extra: &[u8]| {
        let mut frame = vec![7; 16];
        super::add(&mut frame, b"VP8 ", b"odd").unwrap();
        if !extra.is_empty() {
            super::add(&mut frame, b"note", extra).unwrap();
        }
        frame
    };
    let bytes = webp(&[
        (b"VP8X", b"\x1e\0\0\0sizes!"),
        (b"ANIM", b"loops!"),
        (b"ANMF", &frame(HOME)),
        (b"EXIF", HOME),
        (b"XMP ", HOME),
    ]);
    let bytes = [bytes.as_slice(), HOME].concat();
    let kept = webp(&[
        (b"VP8X", b"\x12\0\0\0sizes!"),
        (b"ANIM", b"loops!"),
        (b"ANMF", &frame(b"")),
    ]);
    assert_eq!(bare(&bytes).unwrap(), kept);
}

#[test]
fn a_gif_keeps_its_picture_and_how_it_plays() {
    let screen = b"GIF89a\x01\0\x01\0\x80\0\0rgbRGB";
    let plays = b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0";
    let frame = b"\x21\xf9\x04\0\0\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0";
    let said = |label: &[u8]| {
        let size = [u8::try_from(HOME.len()).unwrap()];
        [label, &size, HOME, &[0]].concat()
    };
    let bytes = [
        screen.as_slice(),
        plays,
        &said(b""),
        &said(b"\x21\xfe"),
        &said(b"\x21\xff\x0bXMP DataXMP"),
        frame,
        b"\x3b",
        HOME,
    ]
    .concat();
    let kept = [screen.as_slice(), plays, b"\0", frame, b"\x3b"].concat();
    assert_eq!(bare(&bytes).unwrap(), kept);
    assert_eq!(bare(&kept).unwrap(), kept);
}

#[test]
fn a_picture_cut_short_is_none_and_never_panics() {
    let camera = camera(3);
    let whole = [
        png(&[(b"IHDR", b"size"), (b"tEXt", HOME), (b"IEND", b"")]),
        jpeg(&[(0xe1, &camera), (0xc0, b"frame"), (0xda, b"scan")]),
        webp(&[(b"VP8X", b"\x0c\0\0\0sizes!"), (b"EXIF", HOME)]),
        b"GIF89a\x01\0\x01\0\0\0\0\x21\xfe\x02hi\0\x3b".to_vec(),
    ];
    for bytes in whole {
        assert!(Picture::found(&bytes).is_some());
        assert!(!has(&bare(&bytes).unwrap(), HOME));
        for at in 0..bytes.len() {
            assert_eq!(bare(&bytes[..at]), None);
            for bits in [1, 0x80, 0xff] {
                let mut bytes = bytes.clone();
                bytes[at] ^= bits;
                let _ = bare(&bytes);
            }
        }
    }
    assert_eq!(bare(b"<svg/>"), None);
}
