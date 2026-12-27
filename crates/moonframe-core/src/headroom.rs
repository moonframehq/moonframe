//! Room for a call into a module's Luau state that is near its memory limit.
//!
//! Luau's collector lets a state grow to about twice what it kept before it
//! clears it, and at the limit an allocation fails with no collection first.
//! So a module that keeps over half its limit could fail on garbage alone.

use {
    mlua::Lua,
    std::{cell::Cell, time::Instant},
};

/// Clears a state before a call, once it is near its limit.
#[derive(Debug)]
pub(crate) struct Headroom {
    limit: usize,
    /// What was left after the last collection, garbage or not.
    kept: Cell<usize>,
}

impl Headroom {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            kept: Cell::new(0),
        }
    }

    /// Whether to collect with `used` bytes in use: over three quarters of
    /// the limit, and an eighth of it more than was kept the last time, so
    /// that a module which keeps that much does not collect in every call.
    fn due(&self, used: usize) -> bool {
        used > self.limit / 4 * 3 && used - self.kept.get().min(used) > self.limit / 8
    }

    /// Call before running the module's code.
    pub(crate) fn make(&self, lua: &Lua) {
        let used = lua.used_memory();
        if !self.due(used) {
            return;
        }
        let started = Instant::now();
        if let Err(error) = lua.gc_collect() {
            tracing::warn!("a Luau state near its memory limit was not cleared: {error}");
        }
        let kept = lua.used_memory();
        self.kept.set(kept);
        let elapsed = started.elapsed();
        crate::perf!(
            elapsed,
            "near the memory limit: collected {used} bytes to {kept} in {elapsed:.1?}"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const MB: usize = 1024 * 1024;

    #[test]
    fn it_collects_near_the_limit_and_again_only_after_growth() {
        let room = Headroom::new(8 * MB);
        assert!(!room.due(5 * MB));
        assert!(room.due(6 * MB + 1));
        // It keeps most of its limit: the next calls do not collect.
        room.kept.set(6 * MB + MB / 2);
        assert!(!room.due(6 * MB + MB / 2));
        assert!(!room.due(7 * MB + MB / 2));
        assert!(room.due(7 * MB + MB / 2 + 1));
        assert!(!room.due(MB));
    }

    /// A state that keeps over half its limit, and lets go of a little in
    /// each call, as a list that is built again does.
    #[test]
    fn garbage_alone_does_not_reach_the_limit() {
        let run = |room: Option<&Headroom>| {
            let lua = Lua::new();
            lua.set_memory_limit(8 * MB).unwrap();
            lua.load(
                "kept = {} for i = 1, 5000 do kept[i] = string.rep('x', 1000) .. i end
                function call() for i = 1, 500 do kept[i] = string.rep('y', 1000) .. i .. tostring({}) end end",
            )
            .exec()?;
            let call = lua.globals().get::<mlua::Function>("call")?;
            for _ in 0..200 {
                if let Some(room) = room {
                    room.make(&lua);
                }
                call.call::<()>(())?;
            }
            Ok::<_, mlua::Error>(())
        };
        let failed = run(None).unwrap_err();
        assert!(failed.to_string().contains("not enough memory"), "{failed}");
        run(Some(&Headroom::new(8 * MB))).unwrap();
    }
}
