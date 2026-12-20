# meridian-layout

A dependency-free model for a stack of live screens on one logical output.
The host owns surfaces, chooses IDs and supplies input. All mutations report
whether state changed. Querying geometry or hitting a target never changes focus.

```rust
use meridian_layout::{Layout, Point, Rect, ScreenId, WindowId};

let mut stack = Layout::new(Rect::new(-800, 0, 800, 600));
stack.add_screen(ScreenId(1));
stack.add_screen(ScreenId(2));
stack.add_window(ScreenId(1), WindowId(10), Rect::new(20, 30, 400, 300));
stack.focus(WindowId(10));

stack.begin_drag(10);
stack.drag_to(210);
let hit = stack.hit_test(Point::new(-770, 250));
assert_eq!(hit.and_then(|h| h.window_local), Some(Point::new(10, 20)));
assert_eq!(stack.hit_test(Point::new(-770, 199)).map(|h| h.screen), Some(ScreenId(2)));
stack.release_drag();
assert_eq!(stack.offset_y(), 0);
assert_eq!(stack.front(), Some(ScreenId(1)));
```

## Coordinates and painting

Use signed logical pixels with positive Y down and half-open bounds. Supply an
output whose pixels fit in global i32 coordinates. Empty outputs suspend hit
testing and painting. Resize ends an active gesture and preserves local placements.
Move a window by supplying its new screen-local top left. Windows may extend off
screen. Nonpositive window sizes and duplicate IDs within a layout are rejected.

Iterate `visible_screens()` and, for each screen, `visible_windows(screen.id)`
in paint order, back to front. Position at the full global `rect` and apply the
global `clip` as a scissor. Window overlap is handled by paint order. If an
offscreen origin exceeds i32 range, `rect` saturates. For exact wider arithmetic
add `local` to the screen origin in i64. Hit coordinates always use the original
unclipped origin. A background hit has no window and blocks screens behind it.

## Input policy

- The first screen is frontmost. Dragging translates it down by the pointer
  delta clamped to the output height. The next screen stays put and remains
  interactive. Release at or past halfway rotates the front to the back.
  Otherwise the front returns to the top. Cancel always returns it.
- For keys, start with `begin_drag(0)`, pass the accumulated vertical distance
  to `drag_to`, bind Enter to `release_drag` and Escape to `cancel_drag`.
  Direct next and previous actions rotate the stack and end any gesture.
- Only `focus` grants keyboard focus. It also raises the target, which must
  intersect a visible slice. Raising alone, moving, clipping and dragging keep
  existing focus. Ending a gesture or rotating clears focus on a hidden screen.
  Removal clears focus on a removed window without selecting another.
  Removing a screen drops its windows and cancels a drag involving it.

## Verification

From the workspace root run `cargo test -p meridian-layout` and
`cargo bench -p meridian-layout --bench layout`. The optimized benchmark
reports median nanoseconds per step for a fixed trace with three screens and
32 windows each. It covers model work only. No display or input device is required.
