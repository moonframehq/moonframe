//! The preview stores just a layout name. No account or transcript data.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::catalog::THEMES;

pub fn path() -> Option<PathBuf> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    Some(root.join("lumen-tui-preview/layout"))
}

pub fn load(path: &Path) -> io::Result<Option<usize>> {
    match fs::read_to_string(path) {
        Ok(name) => Ok(THEMES.iter().position(|theme| theme.name == name.trim())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn save(path: &Path, index: usize) -> io::Result<()> {
    use io::Write;
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = writeln!(file, "{}", THEMES[index].name).and_then(|_| {
        drop(file);
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
