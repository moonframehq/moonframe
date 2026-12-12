//! GPUI paints and hit-tests the controls normally. A hole in the native
//! layer reveals them without resizing the picture or copying its pixels.
//! A second, solid part of the mask fades the picture back over the hole.
#![allow(unsafe_code, reason = "Core Animation masks on the main thread")]

use {
    gpui_kit::{Pixels, Size},
    metal::{MetalLayer, foreign_types::ForeignType as _},
    moonframe_core::VideoPanel,
    objc2::{class, msg_send, rc::Retained, runtime::AnyObject},
    objc2_core_graphics::{CGMutablePath, CGPath},
    objc2_foundation::{NSPoint, NSRect, NSSize, ns_string},
    std::{cell::RefCell, ptr},
};

struct Panel {
    layout: (VideoPanel, Size<Pixels>, f32),
    cover: Retained<AnyObject>,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Mask(RefCell<Option<Panel>>);

impl Mask {
    pub(super) fn update(&self, layer: &MetalLayer, panel: Option<VideoPanel>, size: Size<Pixels>) {
        let mut current = self.0.borrow_mut();
        let raw = layer.as_ptr().cast::<AnyObject>();
        let Some(panel) = panel else {
            if current.take().is_some() {
                // SAFETY: the surface owns this layer for the whole call.
                unsafe {
                    let _: () = msg_send![raw, setMask: ptr::null::<AnyObject>()];
                }
            }
            return;
        };
        let opacity = if panel.visible {
            0f32
        } else {
            1.
        };

        let scale = crate::zoom::scale();
        let layout = (
            VideoPanel {
                visible: true,
                ..panel
            },
            size,
            scale,
        );
        if let Some(old) = current.as_mut().filter(|old| old.layout == layout) {
            // SAFETY: the retained cover is a CAShapeLayer. Only visibility
            // changes animate, never the geometry during window resize.
            unsafe {
                if panel.visible != old.visible {
                    old.visible = panel.visible;
                    let _: () = msg_send![&*old.cover, setOpacity: opacity];
                }
            }
            return;
        }
        let points = |n: f32| f64::from(n * scale);
        let width = f64::from(size.width);
        let height = f64::from(size.height);
        let inset = points(panel.inset);
        let radius = points(panel.radius);
        let bounds = NSRect::new(NSPoint::ZERO, NSSize::new(width, height));
        let rect = NSRect::new(
            NSPoint::new(inset, points(panel.bottom)),
            NSSize::new((width - 2. * inset).max(0.), points(panel.height)),
        );
        // SAFETY: CAShapeLayer retains the path and its sublayers. The
        // paths are made and released here, with no transform.
        unsafe {
            let mask: Retained<AnyObject> = msg_send![class!(CAShapeLayer), new];
            let cover: Retained<AnyObject> = msg_send![class!(CAShapeLayer), new];
            let solid = CGPath::with_rect(bounds, ptr::null());
            let _: () = msg_send![&*cover, setPath: &*solid];
            let _: () = msg_send![&*cover, setFrame: bounds];
            let _: () = msg_send![&*cover, setOpacity: opacity];
            let path = CGMutablePath::new();
            CGMutablePath::add_rect(Some(&path), ptr::null(), bounds);
            CGMutablePath::add_rounded_rect(Some(&path), ptr::null(), rect, radius, radius);
            if let Some(bubble) = panel.preview {
                let rect = NSRect::new(
                    NSPoint::new(
                        points(bubble.left),
                        points(panel.bottom + panel.height + bubble.gap),
                    ),
                    NSSize::new(points(bubble.width), points(bubble.height)),
                );
                CGMutablePath::add_rounded_rect(Some(&path), ptr::null(), rect, radius, radius);
            }
            let _: () = msg_send![&*mask, setFrame: bounds];
            let _: () = msg_send![&*mask, setFillRule: ns_string!("even-odd")];
            let _: () = msg_send![&*mask, setPath: &*path];
            let _: () = msg_send![&*mask, addSublayer: &*cover];
            let _: () = msg_send![raw, setMask: &*mask];
            *current = Some(Panel {
                layout,
                cover,
                visible: panel.visible,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::video::panel::Mask,
        gpui_kit::{px, size},
        metal::{MetalLayer, foreign_types::ForeignType as _},
        moonframe_core::VideoPanel,
        objc2::{msg_send, runtime::AnyObject},
        objc2_core_graphics::CGPath,
        objc2_foundation::NSPoint,
        std::ptr,
    };

    #[test]
    fn controls_reveal_only_the_bottom_panel_and_fade_without_replacing_the_mask() {
        let mask = Mask::default();
        let layer = MetalLayer::new();
        let size = size(px(800.), px(600.));
        let mut panel = VideoPanel {
            inset: 20.,
            bottom: 16.,
            height: 90.,
            radius: 10.,
            visible: true,
            preview: Some(moonframe_core::VideoPreview {
                left: 100.,
                width: 180.,
                height: 100.,
                gap: 10.,
            }),
        };
        mask.update(&layer, Some(panel), size);
        // SAFETY: the layer owns its mask and its shape owns the path
        // until we remove it below. No transform is requested.
        unsafe {
            let raw = layer.as_ptr().cast::<AnyObject>();
            let shape: *mut AnyObject = msg_send![raw, mask];
            assert!(!shape.is_null());
            let path: *const CGPath = msg_send![shape, path];
            let opaque =
                |x, y| CGPath::contains_point(path.as_ref(), ptr::null(), NSPoint::new(x, y), true);
            assert!(opaque(400., 300.));
            assert!(opaque(5., 50.));
            assert!(opaque(21., 17.));
            assert!(!opaque(400., 50.));
            assert!(!opaque(190., 160.));
            assert!(opaque(190., 111.));
            assert!(opaque(400., 160.));
            panel.visible = false;
            mask.update(&layer, Some(panel), size);
            let same: *mut AnyObject = msg_send![raw, mask];
            assert_eq!(shape, same);
            let opacity: Option<f32> = mask
                .0
                .borrow()
                .as_ref()
                .map(|panel| msg_send![&*panel.cover, opacity]);
            assert_eq!(opacity, Some(1.));
            mask.update(&layer, None, size);
            let gone: *mut AnyObject = msg_send![raw, mask];
            assert!(gone.is_null());
        }
    }
}
