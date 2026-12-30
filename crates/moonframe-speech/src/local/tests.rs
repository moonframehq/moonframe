//! What the providers' tests share: models that are there without fetching.

use {super::Store, std::path::PathBuf};

/// Empty files as long as those of the language pack `pack`, in the folder
/// of `store`, which has not looked at them yet.
pub(crate) fn stand_in(store: &Store, pack: &str) -> Vec<PathBuf> {
    super::tiny::files(pack)
        .into_iter()
        .map(|file| {
            let path = store.dir.join(file.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::File::create(&path)
                .unwrap()
                .set_len(file.size)
                .unwrap();
            path
        })
        .collect()
}

struct Deaf;

impl speech_engine::Stt for Deaf {
    fn transcribe(
        &self,
        _: &[f32],
        _: &std::sync::atomic::AtomicBool,
    ) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
}

#[test]
fn deleting_a_model_leaves_the_others_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().into());
    let parakeet = store.parakeet_files();
    *store.parakeet.lock().unwrap() = Some(std::sync::Arc::new(Deaf));
    store.remove(&store.pack_files("fr-de")).unwrap();
    store.remove(&store.voice_files()).unwrap();
    assert!(store.loaded());
    store.remove(&parakeet).unwrap();
    assert!(!store.loaded());
}
