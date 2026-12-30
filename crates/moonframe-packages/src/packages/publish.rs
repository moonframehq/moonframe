//! Publish the reviewed files of a linked plugin, never the private Git
//! history, index or remotes of the folder the author works in.

use {
    crate::packages::{
        Contents, List,
        git::{git, git_with},
        printable,
        source::package_name,
    },
    sha2::{Digest as _, Sha256},
    std::{fs, path::Path, process::Command},
    tempfile::TempDir,
};

const USAGE: &str = "mod publish NAME OWNER/REPO [--existing] [--public REVIEW]";

pub(super) fn run(user: &Path, args: &[&str]) -> Result<(), String> {
    let [name, repo, options @ ..] = args else {
        return Err(USAGE.into());
    };
    let (existing, options) = match options {
        ["--existing", rest @ ..] => (true, rest),
        _ => (false, options),
    };
    let approval = match options {
        [] => None,
        ["--public", code] => Some(*code),
        _ => return Err(USAGE.into()),
    };
    if !crate::update::valid_repo(repo) || repo.starts_with('-') || repo.ends_with(".git") {
        return Err("Give a GitHub owner/repo, without a URL or .git suffix.".into());
    }
    let list = List::read(user)?;
    let id = list.find(name)?;
    let entry = list
        .package
        .get(&id)
        .filter(|entry| entry.link)
        .ok_or_else(|| {
            format!(
                "{} is not a linked plugin. Use mod link first.",
                printable(&id)
            )
        })?;
    let folder = Path::new(&entry.url);
    let snapshot = Snapshot::new(folder, package_name(repo))?;
    let dir = snapshot.temp.path();
    let url = format!("https://github.com/{repo}");
    let branch = existing.then(|| public_branch(repo)).transpose()?;
    let parent = match &branch {
        Some(branch) => previous(dir, &url, branch, &id)?,
        None => None,
    };
    let review = snapshot.review(&id, repo, branch.as_deref(), parent.as_deref());
    let Some(approved) = approval else {
        let action = if existing {
            "Update"
        } else {
            "Create"
        };
        println!(
            "{action} public repository {url} from {}",
            printable(&entry.url)
        );
        println!("Commit: {}", subject(&id));
        println!("Files to publish:");
        for file in git(dir, &["ls-files", "-z"])?.split_terminator('\0') {
            println!("  {}", printable(file));
        }
        if !snapshot.omitted_pages.is_empty() {
            println!("Pages excluded from publication. Check that no web view needs them:");
            for page in &snapshot.omitted_pages {
                println!("  {}", printable(page));
            }
        }
        if let Some(parent) = parent {
            println!("Changes from {parent}:");
            println!(
                "{}",
                git(dir, &["diff", "--cached", "--name-status", &parent])?
            );
        }
        println!("Review these files for secrets and personal data. No files were uploaded.");
        println!("To make this snapshot public, repeat the command with --public {review}");
        return Ok(());
    };
    if approved != review {
        return Err(
            "The preview does not match. Run again without --public and review the files.".into(),
        );
    }
    let author = gh(&["api", "user", "--jq", r#""\(.id)+\(.login)""#])?;
    let branch = match branch {
        Some(branch) => branch,
        None => {
            gh(&["repo", "create", repo, "--public"])?;
            println!("Created {url}. If the upload fails, preview again with --existing.");
            public_branch(repo)?
        },
    };
    let commit = snapshot.push(&url, &branch, &id, parent.as_deref(), &author)?;
    println!("Published {url}/commit/{commit}");
    println!(
        "Install with: {} mod install github.com/{repo}",
        crate::paths::name()
    );
    Ok(())
}

struct Snapshot {
    temp: TempDir,
    tree: String,
    omitted_pages: Vec<String>,
}

impl Snapshot {
    fn new(folder: &Path, name: &str) -> Result<Self, String> {
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let dir = temp.path();
        // Don't let a calling Git hook redirect any of these writes.
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_COMMON_DIR",
        ] {
            if std::env::var_os(key).is_some() {
                return Err(format!("Run mod publish outside Git hooks ({key} is set)."));
            }
        }
        git(dir, &["init", "--quiet", "--template="])?;
        let folder = folder
            .canonicalize()
            .map_err(|e| format!("{}: {e}", folder.display()))?;
        // Keep the author's work tree so Git applies parent .gitignore
        // files and info/exclude, but treat even tracked files as untracked.
        let list = ["ls-files", "--others", "--exclude-standard", "-z"];
        let files = if folder
            .ancestors()
            .any(|parent| parent.join(".git").exists())
        {
            let index = dir.join(".git/author-index");
            git_with(&folder, &[("GIT_INDEX_FILE", index.as_os_str())], &list)?
        } else {
            git_with(dir, &[("GIT_WORK_TREE", folder.as_os_str())], &list)?
        };
        // A web view loads index.html. Its build inputs can also include
        // pages, so review omissions separately from the runtime bundle.
        let mut omitted_pages = Vec::new();
        let mut has_page = false;
        for file in files.split_terminator('\0') {
            if excluded(file) {
                continue;
            }
            let page = package_name(file) == "index.html";
            if !publishable(file) {
                if page {
                    omitted_pages.push(file.to_owned());
                }
                continue;
            }
            has_page |= page;
            let from = folder.join(file);
            let to = dir.join(file);
            let problem = |e: std::io::Error| format!("{}: {e}", printable(file));
            if !from.symlink_metadata().map_err(problem)?.is_file()
                || from.canonicalize().map_err(problem)? != from
            {
                return Err(format!(
                    "Only regular files can be published: {}",
                    printable(file)
                ));
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(problem)?;
            }
            fs::copy(from, to).map_err(problem)?;
        }
        if folder.join("web/index.html").is_file() && !dir.join("web/index.html").is_file() {
            return Err("The plugin's web/index.html is excluded. Check your Git ignore rules before publishing.".into());
        }
        if !has_page && let Some(page) = omitted_pages.first() {
            return Err(format!(
                "{} would be omitted. Move the page under web/ and update its ui.web_view folder, or ignore it in Git if it is private.",
                printable(page)
            ));
        }
        git(dir, &["add", "--force", "--all"])?;
        let contents = Contents::read(dir, name)?;
        if contents.app.is_some() {
            return Err("Only plugins can be published with mod publish.".into());
        }
        contents.check_publication(dir)?;
        let tree = git(dir, &["write-tree"])?;
        Ok(Self {
            temp,
            tree,
            omitted_pages,
        })
    }

    fn review(&self, id: &str, repo: &str, branch: Option<&str>, parent: Option<&str>) -> String {
        let input = format!(
            "{id}\0{repo}\0{}\0{}\0{}\0{}",
            branch.unwrap_or_default(),
            parent.unwrap_or_default(),
            self.tree,
            self.omitted_pages.join("\0")
        );
        Sha256::digest(input)
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn push(
        &self,
        url: &str,
        branch: &str,
        id: &str,
        parent: Option<&str>,
        author: &str,
    ) -> Result<String, String> {
        let dir = self.temp.path();
        let (_, login) = author
            .split_once('+')
            .ok_or("GitHub did not return an author.")?;
        let email = format!("{author}@users.noreply.github.com");
        let identity = [
            ("GIT_AUTHOR_NAME", login.as_ref()),
            ("GIT_AUTHOR_EMAIL", email.as_ref()),
            ("GIT_COMMITTER_NAME", login.as_ref()),
            ("GIT_COMMITTER_EMAIL", email.as_ref()),
        ];
        let message = subject(id);
        let mut args = vec!["commit-tree", &self.tree, "-m", &message];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        let commit = git_with(dir, &identity, &args)?;
        let dest = format!("{commit}:refs/heads/{branch}");
        git(dir, &[
            "-c",
            "credential.helper=",
            "-c",
            "credential.helper=!gh auth git-credential",
            "push",
            "--",
            url,
            &dest,
        ])?;
        Ok(commit)
    }
}

fn excluded(file: &str) -> bool {
    file.split('/').any(|part| {
        part.starts_with('.') || matches!(part, "target" | "node_modules" | "__pycache__")
    })
}

fn publishable(file: &str) -> bool {
    match file.split_once('/') {
        None => matches!(
            file,
            "main.luau"
                | "style.luau"
                | "moonframe.toml"
                | "README.md"
                | "LICENSE"
                | "LICENSE.md"
                | "LICENSE.txt"
                | "CHANGELOG.md"
        ),
        Some(("mods" | "components" | "providers" | "tests" | "assets" | "web", _)) => {
            let name = package_name(file).to_ascii_lowercase();
            if name.ends_with(".wasm") {
                return crate::packages::contents::prebuilt_path(Path::new(file));
            }
            !matches!(
                name.as_str(),
                "credentials.json" | "secrets.json" | "id_rsa" | "id_ed25519"
            ) && !matches!(
                name.rsplit('.').next(),
                Some("pem" | "key" | "env" | "pyc" | "p12" | "pfx")
            )
        },
        _ => false,
    }
}

fn gh(args: &[&str]) -> Result<String, String> {
    let output = Command::new("gh")
        .args(args)
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1")
        .output()
        .map_err(|e| format!("Cannot run GitHub CLI (gh): {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "gh: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn public_branch(repo: &str) -> Result<String, String> {
    let data = gh(&["api", &format!("repos/{repo}")])?;
    checked_branch(repo, &data)
}

fn checked_branch(repo: &str, data: &str) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Repository {
        full_name: String,
        visibility: String,
        default_branch: String,
    }
    let found: Repository = serde_json::from_str(data).map_err(|e| e.to_string())?;
    if found.visibility != "public" || !repo.eq_ignore_ascii_case(&found.full_name) {
        return Err(format!(
            "Expected a public repository at github.com/{repo}."
        ));
    }
    Ok(found.default_branch)
}

fn subject(id: &str) -> String {
    format!("Publish plugin {}", printable(id))
}

/// Never replace an unrelated repository or overwrite a maintainer's edits.
fn previous(dir: &Path, url: &str, branch: &str, id: &str) -> Result<Option<String>, String> {
    let reference = format!("refs/heads/{branch}");
    let heads = git(dir, &["ls-remote", "--heads", "--", url])?;
    if heads.is_empty() {
        return Ok(None);
    }
    git(dir, &[
        "fetch",
        "--quiet",
        "--no-tags",
        "--depth=1",
        "--",
        url,
        &reference,
    ])?;
    if git(dir, &["log", "-1", "--format=%s", "FETCH_HEAD"])? != subject(id) {
        return Err("The latest commit is not a publication of this plugin. Use a new repository or reconcile changes in Git.".into());
    }
    git(dir, &["rev-parse", "FETCH_HEAD"]).map(Some)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
