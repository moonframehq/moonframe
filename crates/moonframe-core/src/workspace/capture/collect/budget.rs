//! Count compact derived Debug without formatting each field name, delimiter
//! or absent option in a large tree. The limit and byte units are unchanged.
//! All user payloads (including escaped text, messages and style overrides)
//! still go through the original bounded formatter. No storage per tree.
use {
    crate::{
        CaptureError, Extras, Frame, List, Look, Node, Sides, Stack, Style, Text,
        workspace::capture::collect::Budget,
    },
    std::fmt::{Debug, Write as _},
};

type Result = std::result::Result<(), CaptureError>;

// Destructure exhaustively so even a newly added optional field must be
// accounted for. "Type { first: , last:  }" with the final ", " removed
// is the fixed cost. All values are charged separately.
// Every option costs at least "None". Fold this into FIXED to charge a
// default style in one subtraction. Some additionally pays for its payload
// and the two parentheses. These are standard Option values, not strings.
macro_rules! fields {
    (@fixed option) => { "None".len() };
    (@fixed $method:ident) => { 0 };
    (@charge $sink:ident, $value:ident, option) => {
        if let Some(inner) = $value {
            $sink.spend("Some()".len() - "None".len())?;
            $sink.debug(inner)?;
        }
    };
    (@charge $sink:ident, $value:ident, boolean) => {
        $sink.spend(if *$value { "true".len() } else { "false".len() })?;
    };
    (@charge $sink:ident, $value:ident, $method:ident) => {
        $sink.$method($value)?;
    };
    ($method:ident, $ty:ident { $($field:ident: $count:ident),+ $(,)? }) => {
        fn $method(&mut self, value: &$ty) -> Result {
            let $ty { $($field),+ } = value;
            const FIXED: usize = concat!(
                stringify!($ty), " { ", $(stringify!($field), ": , ",)+ " }"
            ).len() - ", ".len() $(+ fields!(@fixed $count))+;
            self.spend(FIXED)?;
            $(fields!(@charge self, $field, $count);)+
            Ok(())
        }
    };
}

impl Budget {
    fields!(stack, Stack {
        look: count_look,
        direction: debug,
        frame: count_frame,
        align: debug,
        justify: debug,
        wrap: boolean,
        spread: boolean,
        fit: option,
        selected: boolean,
        scroll_to: option,
        measure: option,
        outside: option,
        action: option,
        extras: count_extras,
        drag: boolean,
        key: option,
        fly: option,
        keys: debug,
        keys_to: option,
        pointer: option,
        children: nodes,
        slots: debug,
        ends: option,
    });

    fields!(text, Text {
        look: count_look,
        text: debug,
        reason_display: option,
        tone: option,
        size: option,
        weight: option,
        truncate: boolean,
        lines: option,
        wrap: boolean,
        strike: boolean,
        syntax: option,
        marks: debug,
        extras: count_extras,
    });

    fields!(list, List {
        look: count_look,
        frame: count_frame,
        id: debug,
        count: debug,
        row_height: debug,
        start: debug,
        rows: nodes,
        range: option,
        scroll_to: option,
        scrollbar: debug,
        ends: option,
    });

    fields!(count_look, Look {
        class: debug,
        style: count_style,
        state: option,
        line: option
    });

    fields!(count_extras, Extras {
        semantic: option,
        declaration: option,
        selection: option,
        layout: option,
        tooltip: option,
        context: option,
        copy: option,
        accessibility_label: option,
        asks: option,
        unasked: boolean,
        held: boolean,
    });

    fields!(count_frame, Frame {
        gap: option,
        padding: option,
        grow: boolean,
        width: option,
        height: option,
        surface: option,
        border: option,
        scroll: debug,
        follow: boolean,
        scrollbar: boolean,
        shrink: boolean,
        self_align: option,
        hug: boolean,
        max_width: option,
        max_height: option,
        float: option,
        area: option,
    });

    fields!(count_style, Style {
        background: option,
        gradient: option,
        color: option,
        border: option,
        border_color: option,
        radius: option,
        padding: sides,
        gap: option,
        margin: sides,
        shadow: option,
        size: option,
        line_height: option,
        weight: option,
        font: option,
        case: option,
        opacity: option,
        width: option,
        height: option,
        transition: option,
        delay: option,
        clip: option,
    });

    fields!(sides, Sides {
        top: option,
        right: option,
        bottom: option,
        left: option
    });

    pub(super) fn node(&mut self, node: &Node) -> Result {
        match node {
            Node::Stack(stack) => {
                self.spend("Stack()".len())?;
                self.stack(stack)
            },
            Node::Text(text) => {
                self.spend("Text()".len())?;
                self.text(text)
            },
            Node::List(list) => {
                self.spend("List()".len())?;
                self.list(list)
            },
            // Includes new variants and all their descendants.
            _ => self.debug(node),
        }
    }

    fn nodes(&mut self, nodes: &[Node]) -> Result {
        self.spend("[]".len())?;
        for (index, node) in nodes.iter().enumerate() {
            if index != 0 {
                self.spend(", ".len())?;
            }
            self.node(node)?;
        }
        Ok(())
    }

    fn debug(&mut self, value: &impl Debug) -> Result {
        write!(self, "{value:?}").map_err(|_| CaptureError::Limit)
    }
}
