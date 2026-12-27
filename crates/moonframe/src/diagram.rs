//! `ui.diagram`: moonframe-diagram's view, kept by mod and `id` like any
//! hosted view. The mod gives the document and the selection as props and
//! hears each edit as a message to its `update`, so it keeps the document
//! and its undo; the view never changes the document by itself.
//!
//! The user copies a diagram as Mermaid with ⌘C in it, or from a control
//! given its text (`export` as `mermaid`); a mod cannot put anything on the
//! clipboard by itself.
//!
//! Props ([`read`]): `mermaid` or `dot` text, `shapes` and `links` (an
//! editor's document, every shape placed) or `document` (nodes, edges,
//! groups, a sequence's messages and notes, laid out when unplaced), `mode`, `tool`,
//! `selected`, `highlight`, `pins`, `pinned`, `camera`, `scroll`. Messages ([`tell`]):
//! `selected`, `moved`, `resized`, `created`, `connected`, `deleted`,
//! `edited`, `opened`, `zoom`, `tool`, `pin`, `spots`, the names the Luau `diagram`
//! component sends, so a mod can use either.

// keep-sorted start
#[cfg(all(test, feature = "capture"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod bench;
mod export;
#[cfg(all(test, feature = "capture"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod export_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod fit_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod host_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod pin_tests;
mod read;
mod tell;
// keep-sorted end

use {
    crate::hosted::{HostView, Messenger, Registry, ViewInit},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::Data,
    moonframe_diagram::view::{DiagramEvent, DiagramView},
};

/// Registers the view as `diagram`, which `ui.diagram` names.
pub(crate) fn register(registry: &mut Registry) {
    registry.insert("diagram", DiagramHost::new);
}

pub(crate) struct DiagramHost {
    view: Entity<DiagramView>,
    /// The document as the mod last gave it, so a new selection alone does
    /// not lay it out again.
    document: Data,
    /// A document to show, waiting for a frame with a window to measure
    /// its labels in.
    waiting: Option<moonframe_diagram::Diagram>,
    /// Why the `mermaid` or `dot` text given is not a diagram.
    problem: Option<String>,
    /// The last `camera` request acted on, by its `seq`.
    camera_seq: Option<Data>,
    /// The last `export` request acted on, by its `seq`.
    export_seq: Option<Data>,
    /// Exports asked for, done once the view has laid the document out;
    /// a new document turns them down, as theirs is gone.
    asked: Vec<read::Hand>,
    messenger: Messenger,
    /// The view's `id`, naming its exported files.
    name: String,
    /// A fit asked for with a new document, done once that document is
    /// the view's.
    fit_waiting: Option<read::Camera>,
    _events: Subscription,
    /// Draws again when a background layout lands, for the exports
    /// waiting on it.
    _laid_out: Subscription,
}

impl DiagramHost {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.new(DiagramView::new);
        let messenger: Messenger = init.messenger();
        let tells = messenger.clone();
        let events = cx.subscribe(&view, move |_, _, event: &DiagramEvent, _| {
            tells.send(tell::message(event))
        });
        let laid_out = cx.observe(&view, |host: &mut Self, _, cx| {
            if !host.asked.is_empty() {
                cx.notify();
            }
        });
        let mut host = Self {
            view,
            document: Data::Nil,
            waiting: None,
            problem: None,
            camera_seq: None,
            export_seq: None,
            asked: Vec::new(),
            messenger,
            name: format!("{}-{}", init.owner(), init.id()),
            fit_waiting: None,
            _events: events,
            _laid_out: laid_out,
        };
        host.set_props(init.props(), cx);
        host
    }
}

impl HostView for DiagramHost {
    fn set_props(&mut self, given: &Data, cx: &mut Context<Self>) {
        let props = read::props(given);
        let changed = props.document != self.document;
        if changed {
            self.document = props.document.clone();
            for read::Hand::Export { format, seq, .. } in std::mem::take(&mut self.asked) {
                self.messenger.send(export::told(
                    Err("the diagram changed before it was laid out".to_owned()),
                    &format,
                    seq,
                ));
            }
            match read::diagram(given) {
                Ok(diagram) => {
                    self.problem = None;
                    self.waiting = Some(diagram);
                },
                Err(problem) => self.problem = Some(problem),
            }
        }
        let camera = props
            .camera
            .filter(|(seq, _)| Some(seq) != self.camera_seq.as_ref());
        if let Some((seq, _)) = &camera {
            self.camera_seq = Some(seq.clone());
        }
        if let Some((seq, asked)) = props.export.filter(|(seq, asked)| {
            // Text asked for is kept up to date for as long as it is.
            Some(seq) != self.export_seq.as_ref() || (changed && asked.format == "mermaid")
        }) {
            if self.export_seq.as_ref() == Some(&seq) {
                // What it was told before is not the diagram on show.
                self.messenger.send(export::told(
                    Err("the diagram changed".to_owned()),
                    &asked.format,
                    seq.clone(),
                ));
            }
            self.export_seq = Some(seq.clone());
            let place = export::place(self.messenger.owner(), &self.name, asked.to.as_deref());
            let format = asked.format;
            self.asked.push(read::Hand::Export { format, seq, place });
        }
        self.view.update(cx, |view, cx| {
            view.set_mode(props.mode, cx);
            view.set_tool(props.tool, cx);
            if view.selected() != props.selected.as_slice() {
                view.set_selected(props.selected, cx);
            }
            view.set_highlight(props.highlight, cx);
            view.set_pins(props.pins, props.pinned, cx);
            view.set_scroll_needs_focus(props.scroll_needs_focus);
            match camera.map(|(_, ask)| ask) {
                // The waiting document is the one to fit, after render
                // hands it over.
                Some(fit @ (read::Camera::Fit | read::Camera::KeepFit))
                    if self.waiting.is_some() =>
                {
                    // One asked for outright is not made a lesser one.
                    if !matches!(self.fit_waiting, Some(read::Camera::Fit)) {
                        self.fit_waiting = Some(fit);
                    }
                },
                Some(read::Camera::Fit) => view.fit(cx),
                Some(read::Camera::KeepFit) => view.keep_fit(cx),
                Some(read::Camera::ZoomBy(by)) => view.zoom_by(by, cx),
                Some(read::Camera::ZoomTo(to)) => view.zoom_to(to, cx),
                None => {},
            }
        });
        cx.notify();
    }
}

impl Render for DiagramHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(diagram) = self.waiting.take() {
            let fit = self.fit_waiting.take();
            self.view.update(cx, |view, cx| {
                view.set_diagram(diagram, window, cx);
                match fit {
                    Some(read::Camera::KeepFit) => view.keep_fit(cx),
                    Some(_) => view.fit(cx),
                    None => {},
                }
            });
        }
        // An export waits for the layout of the document it was asked
        // with; only the SVG text is made here, the file in the background.
        // Text that is no diagram has none to export: the view still shows
        // the last one that was.
        if !self.view.read(cx).is_laying_out() {
            for hand in std::mem::take(&mut self.asked) {
                let read::Hand::Export { format, seq, place } = hand;
                let place = match (&self.problem, place) {
                    (Some(problem), _) => Err(problem.clone()),
                    (None, place) => place,
                };
                let place = match place {
                    Ok(place) => place,
                    Err(problem) => {
                        self.messenger
                            .send(export::told(Err(problem), &format, seq));
                        continue;
                    },
                };
                let view = self.view.read(cx);
                if format == "mermaid" {
                    let text = moonframe_diagram::write::mermaid(view.diagram());
                    self.messenger
                        .send(export::told(Ok(export::Made::Text(text)), &format, seq));
                    continue;
                }
                let svg = moonframe_diagram::view::export_svg(
                    view.diagram(),
                    view.layout(),
                    &view.highlighted(),
                    window,
                    cx,
                );
                let (messenger, renderer) = (self.messenger.clone(), cx.svg_renderer());
                cx.background_spawn(async move {
                    let done =
                        export::write(&svg, &format, place, &renderer).map(export::Made::File);
                    messenger.send(export::told(done, &format, seq));
                })
                .detach();
            }
        }
        let problem = self.problem.clone().map(|problem| {
            let theme = cx.theme();
            div()
                .absolute()
                .top_2()
                .left_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(theme.background)
                .text_color(theme.danger)
                .text_sm()
                .child(problem)
        });
        div()
            .relative()
            .size_full()
            .child(self.view.clone())
            .children(problem)
    }
}
