//! Cold compilation for a window's background reader. Workers return only
//! temporary compiler output. Allocate long-lived cache entries on the reader.
use {
    super::{COMPILED, MAX_COMPILED, MAX_COMPILED_BYTES, compiler},
    std::{cmp::Reverse, collections::HashSet, sync::Arc, thread},
};

fn compile_batch<'a>(sources: &[&'a Arc<str>]) -> Vec<(&'a Arc<str>, Vec<u8>)> {
    let compiler = compiler();
    sources
        .iter()
        .filter_map(|&source| {
            // Syntax errors still go through the normal text-mode loader.
            Some((source, compiler.compile(source.as_ref()).ok()?))
        })
        .collect()
}

fn install(batch: Vec<(&Arc<str>, Vec<u8>)>) {
    COMPILED.with_borrow_mut(|cache| {
        for (source, bytecode) in batch {
            cache.insert(source.clone(), bytecode.into());
        }
    });
}

/// Fall back to streaming compilation for inputs too large to stage together.
pub(crate) fn compile_ahead<'a>(
    sources: impl Iterator<Item = &'a Arc<str>>,
    workers: usize,
) -> bool {
    if workers < 2 {
        return false;
    }
    let mut seen = HashSet::new();
    let mut bytes: usize = 0;
    let mut jobs = Vec::new();
    for source in sources {
        if !seen.insert(source) || COMPILED.with_borrow(|cache| cache.contains(source)) {
            continue;
        }
        // Leave room for compiler output too. Cache insertion still enforces
        // the exact combined limit, whatever the bytecode size.
        bytes = bytes.saturating_add(source.len());
        if bytes > MAX_COMPILED_BYTES / 2 || jobs.len() >= MAX_COMPILED {
            return false;
        }
        jobs.push(source);
    }
    // Spread the largest files across workers.
    jobs.sort_unstable_by_key(|source| Reverse(source.len()));
    let mut batches: Vec<Vec<_>> = (0..workers).map(|_| Vec::new()).collect();
    for (index, source) in jobs.into_iter().enumerate() {
        batches[index % workers].push(source);
    }
    thread::scope(|scope| {
        let mut handles = Vec::new();
        for batch in batches.iter().skip(1).filter(|batch| !batch.is_empty()) {
            let handle = thread::Builder::new().spawn_scoped(scope, move || compile_batch(batch));
            handles.push((batch, handle));
        }
        install(compile_batch(&batches[0]));
        for (batch, handle) in handles {
            let result = handle.ok().and_then(|handle| handle.join().ok());
            install(result.unwrap_or_else(|| compile_batch(batch)));
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::vm::{CachedChunk, clear_compiled_cache, compiled_cache_stats},
    };

    #[test]
    fn warms_exact_sources_and_leaves_bad_text_for_diagnostics() {
        clear_compiled_cache();
        let good = ["return 123", "return 456", "return 'word'"].map(Arc::<str>::from);
        let bad = Arc::from("return (");
        let inputs = good.iter().chain([&good[0], &bad]);
        assert!(compile_ahead(inputs, 2));
        assert_eq!(compiled_cache_stats().0, good.len());
        for source in good {
            assert!(COMPILED.with_borrow(|cache| {
                cache
                    .entries
                    .get(&source)
                    .is_some_and(|entry| Arc::ptr_eq(&entry.key, &source))
            }));
        }
        assert!(CachedChunk::get(&bad).is_none());
        assert!(CachedChunk::get("return 124").is_none());
    }

    #[test]
    fn too_many_sources_fall_back_without_partial_installation() {
        clear_compiled_cache();
        let inputs: Vec<_> = (0..=MAX_COMPILED)
            .map(|n| Arc::from(format!("return {n}")))
            .collect();
        assert!(!compile_ahead(inputs.iter(), 2));
        assert_eq!(compiled_cache_stats(), (0, 0));
    }
}
