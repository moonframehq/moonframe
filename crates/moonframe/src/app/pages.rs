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
        let access = match self.workspace.page_access(from) {
            Ok(access) => access,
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
            #[cfg(any(feature = "acp", feature = "chat"))]
            let mut capture = None;
            let told = match working.await {
                Ok(Told::Heard(heard)) => Ok(heard),
                Ok(Told::Picture(png)) if asked.current() => {
                    let allowed = this.update(cx, |app, _| {
                        app.workspace.page_access(&from).as_ref() == Ok(&access)
                    });
                    if !matches!(allowed, Ok(true)) {
                        return;
                    }
                    let owner = access.owner.clone();
                    cx.background_spawn(async move {
                        page_pictures::capture(&paths::images(), &owner, &png)
                            .map(|(shot, expired)| {
                                let path = shot.path.to_string_lossy().into_owned();
                                let mut fields =
                                    BTreeMap::from([("picture".to_owned(), path.into())]);
                                if !expired.is_empty() {
                                    let paths = expired
                                        .into_iter()
                                        .map(|p| p.to_string_lossy().into_owned().into())
                                        .collect();
                                    fields.insert("expired".to_owned(), Data::List(paths));
                                }
                                (shot, fields)
                            })
                            .map_err(|error| format!("the picture was not kept: {error}"))
                    })
                    .await
                    .map(|(_shot, fields)| {
                        #[cfg(any(feature = "acp", feature = "chat"))]
                        {
                            capture = Some(_shot);
                        }
                        fields
                    })
                },
                Ok(Told::Picture(_)) => Err("picture cancelled".into()),
                Err(problem) => Err(problem),
            };
            let _ = this.update(cx, |app, cx| {
                // A name may now belong to another mod or mounted copy.
                if app.workspace.page_access(&from).as_ref() != Ok(&access) {
                    return;
                }
                let result = asked.finish(&request.act, told);
                let Some(answer) = request.answer(result) else {
                    return;
                };
                #[cfg(any(feature = "acp", feature = "chat"))]
                if asked.current()
                    && let Some(shot) = capture
                    && let Ok(owner) = app.workspace.page_access(&access.owner)
                {
                    app.pictures.publish(owner, shot);
                }
                app.deliver(&from, answer, cx);
            });
        })
        .detach();
    }
}
