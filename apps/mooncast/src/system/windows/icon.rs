//! An app's icon as the Start menu has it.

use {
    super::{Com, address},
    crate::{apps::Found, system::SIDE},
    windows::Win32::{
        Foundation::SIZE,
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
            HBITMAP, ReleaseDC,
        },
        UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY},
    },
};

pub(crate) fn icon(app: &Found) -> Option<Vec<u8>> {
    let _com = Com::start();
    let side = SIDE as i32;
    // SAFETY: COM runs on this thread; the picture is ours, and deleted.
    let pixels = unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&address(app), None).ok()?;
        let picture = item
            .GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY)
            .ok()?;
        let pixels = pixels(picture);
        let _ = DeleteObject(picture.into());
        pixels?
    };
    png(&straight(pixels))
}

/// `picture`'s pixels from the top: blue, green, red and alpha.
///
/// # Safety
///
/// `picture` is a live bitmap of [`SIDE`] pixels a side.
unsafe fn pixels(picture: HBITMAP) -> Option<Vec<u8>> {
    let mut bytes = vec![0; (SIDE * SIDE * 4) as usize];
    let mut form = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIDE as i32,
            // Upwards, so the first row is the top one.
            biHeight: -(SIDE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: the caller's word; the buffer holds that many rows of that form.
    let rows = unsafe {
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            picture,
            0,
            SIDE,
            Some(bytes.as_mut_ptr().cast()),
            &raw mut form,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        rows
    };
    (rows == SIDE as i32).then_some(bytes)
}

/// The shell's pixels as a PNG has them: red first, and not dimmed by alpha.
fn straight(mut bytes: Vec<u8>) -> Vec<u8> {
    // An old icon has no alpha at all.
    let solid = bytes.iter().skip(3).step_by(4).all(|alpha| *alpha == 0);
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = u32::from(pixel[3]);
        if solid {
            pixel[3] = 255;
        } else {
            for part in &mut pixel[..3] {
                let full = (u32::from(*part) * 255).checked_div(alpha);
                *part = full.unwrap_or_default().min(255) as u8;
            }
        }
    }
    bytes
}

fn png(pixels: &[u8]) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_put_back_as_they_were() {
        assert_eq!(straight(vec![0, 64, 128, 128]), [255, 127, 0, 128]);
        assert_eq!(straight(vec![1, 2, 3, 0]), [3, 2, 1, 255]);
    }
}
