//! Location stays out of state until explicitly requested. Never write EXIF
//! from the source into an exported file.
use exif::{In, Tag, Value};

pub(super) fn gps(bytes: &[u8]) -> Option<[f64; 2]> {
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(bytes))
        .ok()?;
    let coordinate = |value, reference, positive, negative, limit| {
        let Value::Rational(v) = &exif.get_field(value, In::PRIMARY)?.value else {
            return None;
        };
        let [d, m, s] = v.as_slice() else {
            return None;
        };
        let raw = d.to_f64() + m.to_f64() / 60. + s.to_f64() / 3600.;
        if !raw.is_finite() || raw > limit {
            return None;
        }
        let Value::Ascii(sign) = &exif.get_field(reference, In::PRIMARY)?.value else {
            return None;
        };
        let sign = *sign.first()?.first()?;
        if sign == positive {
            Some(raw)
        } else if sign == negative {
            Some(-raw)
        } else {
            None
        }
    };
    Some([
        coordinate(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'N', b'S', 90.)?,
        coordinate(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'E', b'W', 180.)?,
    ])
}
