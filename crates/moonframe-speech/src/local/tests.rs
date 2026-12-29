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
