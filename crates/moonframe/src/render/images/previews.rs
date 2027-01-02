//! Film Lab generates immutable JPEGs. Keep them out of GPUI's application
//! asset cache, and release retired decodes on the next preview draw.
use {
    gpui_kit::*,
    std::{
        cell::RefCell,
        collections::HashMap,
        path::{Path, PathBuf},
        sync::Arc,
    },
};

struct WindowCache {
    images: Entity<RetainAllImageCache>,
    paths: Vec<Arc<Path>>,
    frame: Option<u64>,
    _closed: Subscription,
}

thread_local! {
    static WINDOWS:RefCell<HashMap<WindowId,WindowCache>>=RefCell::new(HashMap::new());
}

pub(super) fn transient(path: &Path) -> bool {
    path.is_absolute()
        && path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("mf-preview-"))
}

// Enough for the visible page, swatches, split view and loupe together.
const MAX: usize = 40;

fn touch(paths: &mut Vec<Arc<Path>>, path: &Arc<Path>, sweep: bool) -> Vec<Arc<Path>> {
    if !sweep && paths.last() == Some(path) {
        return Vec::new();
    }
    let mut retired = Vec::new();
    paths.retain(|p| {
        if p == path {
            return false;
        }
        if sweep && moonframe_photo::preview_size(p).is_none() {
            retired.push(p.clone());
            return false;
        }
        true
    });
    if paths.len() >= MAX {
        retired.push(paths.remove(0));
    }
    paths.push(path.clone());
    retired
}

pub(super) fn picture(path: PathBuf) -> Img {
    let file: Arc<Path> = path.into();
    img(move |window: &mut Window, cx: &mut App| {
        let id = window.window_handle().window_id();
        let (cache, gone) = WINDOWS.with_borrow_mut(|windows| {
            let kept = windows.entry(id).or_insert_with(|| WindowCache {
                images: RetainAllImageCache::new(cx),
                paths: Vec::new(),
                frame: None,
                _closed: cx.on_window_closed(move |_, closed| {
                    if closed == id {
                        WINDOWS.with_borrow_mut(|windows| windows.remove(&id));
                    }
                }),
            });
            let frame = super::super::viewer::frame(id);
            let sweep = kept.frame.replace(frame) != Some(frame);
            (kept.images.clone(), touch(&mut kept.paths, &file, sweep))
        });
        if !gone.is_empty() {
            cache.update(cx, |cache, cx| {
                for path in gone {
                    cache.remove(&Resource::Path(path), window, cx);
                }
            });
        }
        let result =
            AnyImageCache::from(cache.clone()).load(&Resource::Path(file.clone()), window, cx);
        debug_assert!(cache.read(cx).len() <= MAX);
        result
    })
}

#[cfg(test)]
mod tests {
    use {
        super::{MAX, touch},
        std::path::PathBuf,
    };
    #[test]
    fn window_cache_stays_bounded_even_before_a_sweep() {
        let mut paths = Vec::new();
        for i in 0..500 {
            let path = PathBuf::from(format!("live-{i}")).into();
            let retired = touch(&mut paths, &path, false);
            assert_eq!(retired.len(), usize::from(i >= MAX));
            assert!(paths.len() <= MAX);
        }
    }
    #[test]
    fn retired_decodes_leave_the_window_cache() {
        let mut paths = Vec::new();
        for i in 0..500 {
            let path = PathBuf::from(format!("expired-{i}")).into();
            let retired = touch(&mut paths, &path, true);
            assert_eq!(retired.len(), usize::from(i > 0));
            assert_eq!(paths.len(), 1);
        }
    }
}
