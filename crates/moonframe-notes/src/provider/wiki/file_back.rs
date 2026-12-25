//! Filing a question's answer back into the wiki (plans/commonplace.md 3.5):
//! a page of its own, listed in `index.md`, logged and committed as one
//! accepted run of the assistant's.

use {
    super::{super::session::VaultSession, Run, Status, history, now_ms, read, summary},
    crate::{
        Actor, Error,
        wiki::{self, Touched},
    },
    serde_json::{Value, json},
};

pub(super) fn file_back(
    vault: &VaultSession,
    runs: &mut Vec<Run>,
    question: &str,
    answer: &str,
    today: &str,
) -> Result<Value, Error> {
    if question.is_empty() || answer.is_empty() {
        return Err(Error::Invalid("nothing to file back".to_string()));
    }
    if vault.wiki_held() {
        return Err(Error::Invalid(
            "a wiki run is going; file it back once it ends".to_string(),
        ));
    }
    vault.absorb_external()?;
    let title = wiki::title_for(question);
    let mut path = format!("wiki/{title}.md");
    let mut n = 2;
    while vault.root().join(&path).exists() {
        path = format!("wiki/{title} {n}.md");
        n += 1;
    }
    let page = wiki::answer_page(question, answer, today);
    vault.write_unrecorded(&path, &page, None)?;
    let plain = wiki::summary_of(answer);
    let first_line = if plain.is_empty() {
        question
    } else {
        plain.as_str()
    };
    let index = read(vault, "index.md")?;
    // Listed by the name it got, `Question 2` when the first is taken.
    let name = path
        .strip_prefix("wiki/")
        .and_then(|rest| rest.strip_suffix(".md"))
        .unwrap_or(&title);
    let listed = wiki::index_with(index.as_deref().unwrap_or(""), "Answers", name, first_line);
    vault.write_unrecorded("index.md", &listed, None)?;
    let mut pages = vec![
        Touched {
            path: path.clone(),
            change: "added".to_string(),
        },
        Touched {
            path: "index.md".to_string(),
            change: if index.is_some() {
                "modified"
            } else {
                "added"
            }
            .to_string(),
        },
    ];
    let entry = wiki::log_entry(today, "query", question, &pages, &[]);
    let log = read(vault, "log.md")?;
    vault.write_unrecorded(
        "log.md",
        &wiki::append_log(log.as_deref().unwrap_or(""), &entry),
        None,
    )?;
    pages.push(Touched {
        path: "log.md".to_string(),
        change: if log.is_some() {
            "modified"
        } else {
            "added"
        }
        .to_string(),
    });
    let parent = history(vault)?.head_oid()?;
    let paths: Vec<&str> = pages.iter().map(|page| page.path.as_str()).collect();
    let commit = vault.commit_run(
        &paths,
        Actor::Assistant,
        &wiki::commit_message("query", question),
    )?;
    let run = Run {
        id: format!("w{}", now_ms()),
        op: "query".to_string(),
        title: question.to_string(),
        day: today.to_string(),
        started_ms: now_ms(),
        status: Status::Accepted,
        parent,
        commit,
        pages,
        entry,
        ..Run::default()
    };
    let answer = json!({ "record": summary(&run), "path": path });
    runs.push(run);
    Ok(answer)
}
