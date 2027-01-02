//! How each element draws itself.

use {
    super::{
        Cx, Draw, Painter, Place,
        extras::with_extras,
        styling::{FrameExt as _, LookExt as _, StyleExt as _},
    },
    crate::{color::ThemeColor, zoom},
    gpui_kit::{
        component::{
            ActiveTheme, Disableable as _, Icon as GpuiIcon, Sizable as _, Theme,
            button::{Button as GpuiButton, ButtonCustomVariant, ButtonVariants as _},
            h_flex,
        },
        *,
    },
    moonframe_core::{
        Align, Badge, Button, Color, Direction, Extras, Fit, FontSize, Icon, Image, Item, Justify,
        Look, Paint, Panel, Part, Region, Resolved, Sides, Space, Stack, States, Text, Token, Tone,
        Variant,
    },
    std::path::Path,
};

/// Whether `stack` has a size of its own, which it keeps.
fn sized(stack: &Stack, style: &moonframe_core::Style) -> bool {
    let frame = &stack.frame;
    frame.width.or(style.width).is_some() || frame.height.or(style.height).is_some()
}

impl<'w> Draw<'w> for Stack {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let in_drag = painter.in_drag;
        painter.in_drag |= self.drag;
        let fly = self.fly.as_deref().and_then(|fly| {
            let key = super::fly::key(fly, painter, place)?;
            Some((fly, key))
        });
        let flier = painter.flier.clone();
        if let Some((_, key)) = &fly {
            painter.flier = Some(key.clone());
        }
        let in_fit = painter.in_fit;
        painter.in_fit |= self.fit.is_some();
        let inside = self.outside.as_ref().map(|_| {
            let inside = super::outside::Inside::default();
            painter.outside.push(inside.clone());
            inside
        });
        let part = match self.direction {
            Direction::Row => Part::Row,
            Direction::Column => Part::Column,
        };
        let look = painter.look(part, &self.look, self.selected, place);
        let revealing = super::reveal::begin(self, painter, place);
        let (children, views) = painter.faded(look.base.opacity, |painter| {
            painter.focusing(!self.keys.is_empty(), |painter| {
                painter.keyed_children(&self.children, place, self.direction, cx)
            })
        });
        if inside.is_some() {
            painter.outside.pop();
        }
        painter.in_drag = in_drag;
        painter.in_fit = in_fit;
        let (handle, revealed, anchoring) = revealing.end(painter);
        let focus = painter.focus_keys(&self.keys, self.keys_to.as_deref(), views, place, cx);
        let theme = cx.theme();
        let element = div()
            .id(place.id())
            .debug_selector(|| self.look.class.first().cloned().unwrap_or_default())
            .flex()
            .look(&look, theme)
            .placed(&self.frame, &look.base, theme)
            .arranged(
                &self.frame,
                &look.base,
                self.direction,
                (Space::Normal, Space::None),
            );
        // Before its siblings, unless it is not to shrink at all.
        let element = if self.fit.is_some() && self.frame.shrink && !sized(self, &look.base) {
            element.flex_shrink(super::fit::GIVES_WAY)
        } else {
            element
        };
        let element = match self.align {
            Align::Stretch => element.items_stretch(),
            Align::Start => element.items_start(),
            Align::Center => element.items_center(),
            Align::End => element.items_end(),
        };
        let element = match self.justify {
            Justify::Start => element.justify_start(),
            Justify::Center => element.justify_center(),
            Justify::End => element.justify_end(),
            Justify::Between => element.justify_between(),
        };
        let element = if self.wrap {
            element.flex_wrap()
        } else {
            element
        };
        let drawn = children.len();
        if self.ends.is_none() {
            super::ends::not_asked(painter, place);
        }
        let ends = self.ends.as_deref().and_then(|ends| {
            super::ends::ends(
                ends,
                self.direction,
                &self.frame,
                handle.as_ref()?,
                painter,
                place,
                cx,
            )
        });
        let reach = self
            .ends
            .as_deref()
            .and_then(|ends| ends.reach_end.as_ref())
            .and_then(|reach| {
                super::reach_end::reader(
                    reach,
                    super::ends::axes(self.direction, &self.frame),
                    handle.as_ref()?,
                    super::reach_end::ContentLength::Children(drawn),
                    super::reach_end::items(&self.children, painter, place.owner),
                    painter,
                    place,
                    cx,
                )
            });
        let children = match self.fit {
            Some(fit) => vec![super::fit::row(self, fit, children, &look.base)],
            None => children,
        };
        let element = element.children(children);
        let element = match &handle {
            Some(handle) => element.scrollbars(
                &self.frame,
                self.direction,
                handle,
                place.part("scrollbar").id(),
            ),
            None => element,
        };
        // Last, after the scrollbar, so no child's index moves.
        let element = element.children(self.measure.as_ref().and_then(|measure| {
            super::stack_measure::reader(
                measure,
                self.direction,
                handle.as_ref()?,
                drawn,
                painter,
                place,
                cx,
            )
        }));
        let element = element.children(ends).children(reach).children(revealed);
        // Hugging only says something across a column.
        let element = if self.frame.hug
            && self.frame.self_align.is_none()
            && place.parent == Direction::Column
        {
            element.self_start()
        } else {
            element
        };
        let element = if self.drag {
            draggable(element, cx)
        } else {
            element
        };
        let element = match &focus {
            Some(focus) => {
                let captured = focus.clone();
                element
                    .track_focus(focus)
                    .capture_any_mouse_down(move |_, window, cx| {
                        if !captured.contains_focused(window, cx) {
                            window.focus(&captured, cx);
                        }
                    })
            },
            None => element,
        };
        let element = match &self.pointer {
            Some(pointer) => super::pointer::attach(element, pointer, place, painter.workspace, cx),
            None => element,
        };
        let element = match (&self.outside, inside) {
            (Some(action), Some(inside)) => {
                super::outside::attach(element, action, inside, place.owner, &place.path, cx)
            },
            _ => element,
        };
        let element = match &self.action {
            Some(action) => covering(element, in_drag)
                .cursor_pointer()
                .on_click(place.click(action, self.extras.held, cx)),
            None => element,
        };
        let element = painter.at_root(element, place);
        let element = with_extras(element, &self.extras, painter, place, cx);
        let element = super::named::stack(element, self);
        let element = match &self.pointer {
            Some(pointer) => super::carry::attach(element, pointer, painter, place, cx),
            None => element.into_any_element(),
        };
        let element = match &handle {
            Some(handle) => super::anchor::wrap(element, anchoring, handle, painter, place),
            None => element,
        };
        // Inside what flies, so that its box is where it is on its way.
        let element = match &painter.solid {
            Some(notes) => notes.noting_stack(element, self, &look, place, cx),
            None => element,
        };
        painter.flier = flier;
        super::fly::wrap(element, fly, &look.base, painter, place, cx)
    }
}

/// Makes a stack move the window as a title bar does: drag it to move,
/// double-click to zoom, and on Linux right-click for the window menu.
/// Windows does all of that itself for a caption area.
fn draggable(element: Stateful<Div>, cx: Cx) -> Stateful<Div> {
    element
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, _| {
                // One drawn again as it was has nowhere to go.
                if this.workspace.is_replay() {
                    return;
                }
                this.drag = event.click_count < 2;
                // One on the desktop has no size to zoom to.
                let zooms = !super::solid::is_noted(window.window_handle().window_id());
                if event.click_count == 2 && zooms {
                    if cfg!(target_os = "macos") {
                        // Zoom or minimize, as the user's settings say.
                        window.titlebar_double_click();
                    } else if !cfg!(target_os = "windows") {
                        window.zoom_window();
                    }
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, _| this.drag = false),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
            if this.drag && event.pressed_button == Some(MouseButton::Left) {
                this.drag = false;
                window.start_window_move();
            } else if event.pressed_button.is_none() {
                this.drag = false;
            }
        }))
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                window.show_window_menu(event.position);
            }
        })
}

/// A control inside a drag area covers it, so pressing the control clicks
/// it rather than moving the window (Windows asks the drag area's hitbox
/// under the pointer, and the area's listeners check it too).
fn covering<E: InteractiveElement>(element: E, in_drag: bool) -> E {
    if in_drag {
        element.occlude()
    } else {
        element
    }
}

impl<'w> Draw<'w> for Panel {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Panel, &self.look, false, place);
        let (actions, children) = painter.faded(look.base.opacity, |painter| {
            let actions =
                painter.children(&self.actions, &place.part("actions"), Direction::Row, cx);
            let children = painter.children(&self.children, place, Direction::Column, cx);
            (actions, children)
        });
        let header_look = painter.look(Part::PanelHeader, &Look::default(), false, place);
        let theme = cx.theme();
        let header = (self.title.is_some() || !actions.is_empty()).then(|| {
            let title = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .typography(&header_look.base, theme)
                .children(self.title.clone());
            h_flex()
                .id(place.part("header").id())
                .flex_shrink_0()
                .gap_1()
                .px_2()
                .min_h(px(34.))
                .border_b_1()
                .border_color(theme.border)
                .look(&header_look, theme)
                .padded(&header_look.base.padding)
                .edges(header_look.base.border, &header_look.base, theme)
                .child(title)
                .children(actions)
        });
        let body_place = place.part("body");
        let body = div()
            .id(body_place.id())
            .flex()
            .flex_1()
            .min_h_0()
            .arranged(
                &self.frame,
                &look.base,
                Direction::Column,
                (Space::Normal, Space::Normal),
            )
            .children(children);
        let body = match painter
            .motion
            .frame_scroll(&body_place.path, self.frame.scroll)
        {
            Some(handle) => body.scrollbars(
                &self.frame,
                Direction::Column,
                &handle,
                body_place.part("scrollbar").id(),
            ),
            None => body,
        };
        // Padding and gap belong to the body, under the header.
        let mut outer = look.clone();
        outer.base.padding = Sides::default();
        outer.base.gap = None;
        let element = div()
            .id(place.id())
            .flex()
            .flex_col()
            .look(&outer, theme)
            .placed(&self.frame, &look.base, theme);
        let element = if look.base.radius.is_some() {
            element.overflow_hidden()
        } else {
            element
        };
        element.children(header).child(body).into_any_element()
    }
}

impl<'w> Draw<'w> for Text {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Text, &self.look, false, place);
        let theme = cx.theme();
        let element = div();
        #[cfg(all(
            test,
            feature = "markdown",
            feature = "studio",
            any(target_os = "macos", target_os = "linux")
        ))]
        let element = crate::e2e::devtools_save::review::observe(element, place.owner, &self.text);
        let mut element = element
            .id(place.id())
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        if let Some(tone) = self.tone {
            element = element.text_color(tone.hsla(theme));
        }
        if let Some(size) = self.size {
            element = element.text_scaled(size, theme);
        }
        if let Some(weight) = self.weight {
            element = element.weighted(weight);
        }
        if self.strike {
            element = element.line_through();
        }
        if self.truncate {
            element = element.min_w_0().truncate();
        }
        if !self.wrap {
            element = element.whitespace_nowrap().flex_shrink_0();
        }
        if let Some(lines) = self.lines {
            element = element
                .min_w_0()
                .line_clamp(usize::from(lines))
                .text_ellipsis();
        }
        let element = element.child(super::text_marks::content(
            self,
            look.base.case,
            painter,
            place,
            theme,
        ));
        with_extras(element, &self.extras, painter, place, cx).into_any_element()
    }
}

impl<'w> Draw<'w> for Button {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let states = States {
            disabled: self.disabled,
            ..States::default()
        };
        let look = painter.look_in(Part::Button, &self.look, states, place);
        let theme = cx.theme();
        // Colored as a hovered ancestor colors it (`.row:hover .pencil`);
        // its opacity is the box around it's, as `faded` says.
        let revealed = look.within_hover.first().and_then(|(group, hover)| {
            let colors = moonframe_core::Style {
                opacity: None,
                ..hover.clone()
            };
            super::styling::hovered(&colors, theme).map(|refine| (group.clone(), refine))
        });
        let fade = super::styling::Fade::of(&look);
        let mut element = GpuiButton::new(place.id());
        match look.base.size {
            _ if self.label.is_empty() => {},
            // A size in pixels goes on the label, which the button otherwise
            // sizes itself; the button keeps its height. A named step is
            // left to the button, as it always was.
            Some(size @ FontSize::Pixels(_)) => {
                element = element.accessibility_label(self.label.clone()).child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_scaled(size, theme)
                        .child(self.label.clone()),
                );
            },
            _ => element = element.label(self.label.clone()),
        }
        element = super::named::button(element, self);
        if let Some(icon) = &self.icon {
            element = element.icon(GpuiIcon::default().path(icon.path()));
        }
        let mut element = match self.variant {
            Variant::Normal => element,
            Variant::Primary => element.primary(),
            Variant::Ghost => element.ghost(),
            Variant::Outline => element.outline(),
            Variant::Danger => element.danger(),
        };
        // A background or text color from the stylesheet makes it a custom
        // button; otherwise the variant decides.
        let background = look.base.background.map(|color| color.hsla(theme));
        let foreground = look.base.color.map(|color| color.hsla(theme));
        if background.is_some() || foreground.is_some() {
            let background = background.unwrap_or(theme.secondary);
            let hover = look
                .hover
                .background
                .map_or(background.opacity(0.85), |color| color.hsla(theme));
            element = element
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(background)
                        .foreground(foreground.unwrap_or(theme.foreground))
                        .hover(hover)
                        .active(background),
                )
                // gpui-component paints a custom button at rest as a 20% tint of
                // its color; the button's own style goes on last, so the color
                // the stylesheet asked for is what shows.
                .bg(background);
        }
        // A button takes one radius: its top left's.
        if let Some(radius) = look.base.radius {
            element = element.rounded(zoom::px(radius.top_left));
        }
        if self.small {
            element = element.small();
            // gpui-component's small button (24px tall, 8px sides) crowds its
            // label; this matches herdr-gpui's compact controls. Icon-only
            // ones keep their 24px square.
            if !self.label.is_empty() {
                element = element.h(px(28.)).px(px(10.));
            }
        }
        // Explicit dimensions override the component's normal and compact sizes.
        if let Some(width) = look.base.width {
            element = element.w(zoom::px(width)).flex_shrink_0();
        }
        if let Some(height) = look.base.height {
            element = element.h(zoom::px(height)).flex_shrink_0();
        }
        // One handler for both: a button keeps only the last `on_click`.
        let send = self
            .action
            .as_ref()
            .map(|action| place.click(action, self.extras.held, cx));
        let copy = self.extras.copy.clone();
        if send.is_some() || copy.is_some() {
            element = element.on_click(move |event, window, cx| {
                if let Some(text) = copy.as_ref().filter(|_| !super::hold::ends()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }
                if let Some(send) = &send {
                    send(event, window, cx);
                }
            });
        }
        let mut element = element.disabled(self.disabled);
        if let Some((group, refine)) = revealed {
            element = element.group_hover(group, refine);
        }
        if self.extras.tooltip.is_none() && self.extras.context.is_none() && !painter.in_drag {
            return fade.around(element.into_any_element());
        }
        // The tooltip and right-click go on a box around the button, which
        // also keeps its clicks from a drag area.
        let extras = Extras {
            copy: None,
            ..self.extras.clone()
        };
        let wrapper = covering(div().id(place.part("control").id()), painter.in_drag)
            .flex_shrink_0()
            .child(element);
        fade.around(with_extras(wrapper, &extras, painter, place, cx).into_any_element())
    }
}

impl<'w> Draw<'w> for Item {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let mut look = painter.look(Part::Item, &self.look, self.selected, place);
        // The default hover goes through the look, which sets the element's
        // one hover style.
        look.hover.background.get_or_insert(Color {
            paint: Paint::Token(Token::ListHover),
            alpha: 1.0,
        });
        let theme = cx.theme();
        let mut element = h_flex()
            .id(place.id())
            .flex_shrink_0()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(theme.radius);
        if self.selected {
            element = element.bg(theme.list_active);
        }
        element = element
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        if let Some(gap) = look.base.gap {
            element = element.gap(zoom::px(gap));
        }
        let detail = self.detail.clone().map(|detail| {
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(detail)
        });
        let badge = self.badge.as_deref().map(|text| {
            pill(
                text,
                None,
                &Resolved::default(),
                place.part("badge").id(),
                theme,
            )
        });
        let element = element
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label.clone()),
            )
            .children(detail)
            .children(badge);
        let element = match &self.action {
            Some(action) => covering(element, painter.in_drag)
                .cursor_pointer()
                .on_click(place.click(action, self.extras.held, cx)),
            None => element,
        };
        let element = with_extras(element, &self.extras, painter, place, cx);
        super::named::item(element, self).into_any_element()
    }
}

impl<'w> Draw<'w> for Badge {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Badge, &self.look, false, place);
        let pill = pill(&self.text, self.tone, &look, place.id(), cx.theme());
        with_extras(pill, &self.extras, painter, place, cx).into_any_element()
    }
}

impl<'w> Draw<'w> for Icon {
    /// The SVG takes the size and color of the text around it, so the box
    /// carries the stylesheet's look and the icon follows.
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Icon, &self.look, false, place);
        let theme = cx.theme();
        let mut element = div()
            .id(place.id())
            .flex()
            .flex_shrink_0()
            .items_center()
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        if let Some(tone) = self.tone {
            element = element.text_color(tone.hsla(theme));
        }
        if let Some(size) = self.size {
            element = element.text_scaled(size, theme);
        }
        let icon = if self.spin
            && let Some(period) = painter.spin_period()
        {
            MovedIcon {
                path: self.name.path().into(),
                by: Moved::Spun(period),
            }
            .into_any_element()
        } else if let Some(scale) = painter.popped {
            MovedIcon {
                path: self.name.path().into(),
                by: Moved::Scaled(scale),
            }
            .into_any_element()
        } else {
            GpuiIcon::default()
                .path(self.name.path())
                .into_any_element()
        };
        with_extras(element.child(icon), &self.extras, painter, place, cx).into_any_element()
    }
}

/// An SVG icon GPUI turns or scales about its middle as it paints it, which
/// leaves its layout alone. Matches `GpuiIcon`'s sizing and inherited text
/// colour.
#[derive(IntoElement)]
struct MovedIcon {
    path: SharedString,
    by: Moved,
}

enum Moved {
    /// Turning inside the painted scene, so it costs no view re-renders.
    Spun(std::time::Duration),
    Scaled(f32),
}

impl RenderOnce for MovedIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let text_size = style.font_size.to_pixels(window.rem_size());
        let path = component::resolve_icon_path(self.path, cx);
        let icon = svg()
            .flex_shrink_0()
            .size(text_size)
            .text_color(style.color)
            .path(path);
        match self.by {
            Moved::Spun(period) => icon.with_timed_transformation(TimedTransformation::rotation(
                period,
                Transformation::default(),
            )),
            Moved::Scaled(scale) => {
                icon.with_transformation(Transformation::scale(size(scale, scale)))
            },
        }
    }
}

impl<'w> Draw<'w> for Image {
    /// The picture fills its own box, which carries the look: a `radius`
    /// rounds the picture itself (avatars). Without a file, or with one
    /// GPUI can't read, the box stays empty at its size.
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Image, &self.look, false, place);
        let theme = cx.theme();
        let folder = painter.folder(place.owner).unwrap_or(Path::new("."));
        let workspace = painter.workspace;
        let owner = place.owner;
        let path = super::images::resolve(self, owner, folder, || {
            workspace
                .roots()
                .layers()
                .map(Path::to_owned)
                .chain([crate::paths::images()])
                .collect()
        });
        let fit = match self.fit {
            Fit::Contain => ObjectFit::Contain,
            Fit::Cover => ObjectFit::Cover,
            Fit::Fill => ObjectFit::Fill,
            Fit::ScaleDown => ObjectFit::ScaleDown,
            Fit::None => ObjectFit::None,
        };
        let Some(path) = path else {
            // Not a picture the view may show: the empty box.
            let mut element = div()
                .id(place.id())
                .flex_shrink_0()
                .look(&look, theme)
                .edges(look.base.border, &look.base, theme);
            if let Some(width) = self.width {
                element = element.w(zoom::px(width));
            }
            if let Some(height) = self.height {
                element = element.h(zoom::px(height));
            }
            return with_extras(element, &self.extras, painter, place, cx).into_any_element();
        };
        if super::viewer::wanted(self) {
            return super::viewer::draw(self, &path, painter, place, cx);
        }
        let mut element = super::images::picture(path)
            .object_fit(fit)
            .id(place.id())
            .flex_shrink_0()
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme);
        if let Some(width) = self.width {
            element = element.w(zoom::px(width));
        }
        if let Some(height) = self.height {
            element = element.h(zoom::px(height));
        }
        with_extras(element, &self.extras, painter, place, cx).into_any_element()
    }
}

/// A badge's rounded label; a tone written on it outranks the stylesheet.
fn pill(
    text: &str,
    tone: Option<Tone>,
    look: &Resolved,
    id: ElementId,
    theme: &Theme,
) -> Stateful<Div> {
    let color = match tone {
        None | Some(Tone::Normal) => theme.muted_foreground,
        Some(tone) => tone.hsla(theme),
    };
    let element = div()
        .id(id)
        .flex_shrink_0()
        .px(px(6.))
        .rounded_full()
        .text_xs()
        .bg(color.opacity(0.15))
        .text_color(color)
        .look(look, theme)
        .edges(look.base.border, &look.base, theme)
        .padded(&look.base.padding);
    match tone {
        Some(_) => element.bg(color.opacity(0.15)).text_color(color),
        None => element,
    }
    .child(text.to_owned())
}

impl<'w> Draw<'w> for Region {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let gap = zoom::px(self.gap.pixels());
        let element = div().flex().min_h_0().min_w_0();
        if self.direction == Direction::Column {
            let element = element.flex_1().flex_col().gap(gap);
            return match self.justify {
                Justify::Start => element.justify_start(),
                Justify::Center => element.justify_center(),
                Justify::End => element.justify_end(),
                Justify::Between => element.justify_between(),
            }
            .children(painter.region(&self.name, place, cx))
            .into_any_element();
        }
        // A row of mods, such as a status bar, never spills onto its
        // neighbours: it takes room in proportion to what it holds, and its
        // members give way as those of a `fit = "all"` row do. Each is as
        // tall as the row, which needs a parent of definite height.
        let in_fit = std::mem::replace(&mut painter.in_fit, true);
        let members: Vec<AnyElement> = painter
            .row_region(&self.name, place, cx)
            .into_iter()
            .map(|member| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(member)
                    .into_any_element()
            })
            .collect();
        painter.in_fit = in_fit;
        element
            .flex_auto()
            .h_full()
            .flex_row()
            .items_stretch()
            .overflow_hidden()
            .child(super::fit::members(members, gap, self.justify))
            .into_any_element()
    }
}

/// A line across the parent's axis, in the stylesheet's `divider` color.
pub(super) fn divider(painter: &Painter<'_, '_>, place: &Place, cx: Cx) -> AnyElement {
    let look = painter.look(Part::Divider, &Look::default(), false, place);
    let theme = cx.theme();
    let color = look
        .base
        .background
        .map_or(theme.border, |color| color.hsla(theme));
    match place.parent {
        Direction::Row => div().w(px(1.)).h_full(),
        Direction::Column => div().h(px(1.)).w_full(),
    }
    .bg(color)
    .flex_shrink_0()
    .into_any_element()
}
