//! `app:page`: what an agent does in a page the mod `from` shows, for a mod
//! the user lets work pages (`pages.control`), and what came of it back.

use {
    super::*,
    crate::{browser::Told, page_pictures},
    moonframe_core::PageRequest,
    std::collections::BTreeMap,
};

impl MoonframeApp {
    pub(super) fn page_request(
        &mut self,
        from: &str,
        request: PageRequest,
        cx: &mut Context<Self>,
    ) {
        let owner = match self.workspace.may_work_pages(from) {
            Ok(owner) => owner,
            Err(problem) => {
                // An agent may wait for what the mod hears.
                match request.answer(Err(problem.clone())) {
                    Some(answer) => self.deliver(from, answer, cx),
                    None => {
                        let problem = Error::new(format!("`app:page`: {problem}"));
                        self.workspace.refuse(from, problem);
                    },
                }
                return;
            },
        };
        let working = (self.browsers).work(from, &request.browser, request.act.clone());
        let asked = self.browsers.asked(from, &request.browser);
        let from = from.to_owned();
        cx.spawn(async move |this, cx| {
            let told = match working.await {
                Ok(Told::Heard(heard)) => Ok(heard),
                Ok(Told::Picture(png)) => {
                    cx.background_spawn(async move {
                        page_pictures::keep(&paths::images(), &owner, &png)
                            .map(|(path, expired)| {
                                let path = path.to_string_lossy().into_owned();
                                let mut fields =
                                    BTreeMap::from([("picture".to_owned(), path.into())]);
                                if !expired.is_empty() {
                                    let paths = expired
                                        .into_iter()
                                        .map(|p| p.to_string_lossy().into_owned().into())
                                        .collect();
                                    fields.insert("expired".to_owned(), Data::List(paths));
                                }
                                fields
                            })
                            .map_err(|error| format!("the picture was not kept: {error}"))
                    })
                    .await
                },
                Err(problem) => Err(problem),
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(answer) = request.answer(asked.still().and(told)) {
                    app.deliver(&from, answer, cx);
                }
            });
        })
        .detach();
    }
}
