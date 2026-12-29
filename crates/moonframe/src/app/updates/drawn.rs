//! An update the app's shell draws itself: what is offered or downloading,
//! told as `app.update`, and what the shell answers with `app:update`. While
//! it does, the pill over the window and the note at the bottom stay away.

use {super::*, moonframe_core::Update};

impl MoonframeApp {
    /// Does what `from` asked with `app:update`. Only the shell may: a
    /// plugin, or a window an agent wrote, could hide an update otherwise.
    pub(crate) fn update_request(&mut self, from: &str, asked: Update, cx: &mut Context<Self>) {
        if from != "shell" && !from.starts_with("shell/") {
            self.workspace.refuse(
                from,
                Error::new("`app:update` is the shell's, and its components'"),
            );
            return;
        }
        match asked {
            Update::Draw => {
                self.updating.drawer = Some(from.to_owned());
                self.tell_update(cx);
                cx.notify();
            },
            Update::Install => self.take_offer(cx),
            Update::Later => {
                let version = self.updating.offer.as_ref().map(|it| it.version.clone());
                if version.is_some() {
                    self.put_off_update(version, cx);
                }
            },
            Update::Cancel => self.cancel_update(cx),
        }
    }

    /// Installs what is offered, or where it can't be, opens its download.
    fn take_offer(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.updating.offer.clone() else {
            return;
        };
        let source = crate::update::source().filter(|source| release.installable(source));
        if let Some(source) = source {
            self.install_update(release, source.clone(), cx);
            return;
        }
        let page = release.asset.map_or(release.page, |asset| asset.url);
        cx.open_url(&page);
    }

    /// Stops the download and offers the release again. Once it is all in,
    /// it installs.
    fn cancel_update(&mut self, cx: &mut Context<Self>) {
        let Step::Installing {
            percent,
            release,
            going,
            ..
        } = &self.updating.step
        else {
            return;
        };
        if *percent == Some(100) {
            return;
        }
        going.store(false, Ordering::Relaxed);
        self.updating.offer = Some(release.clone());
        self.updating.step = Step::No;
        self.tell_update(cx);
        cx.notify();
    }

    /// Whether the install `going` belongs to was not cancelled; from then on
    /// it can't be.
    pub(super) fn commit_update(
        &mut self,
        going: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !going.load(Ordering::Relaxed) {
            return false;
        }
        if let Step::Installing { percent, .. } = &mut self.updating.step {
            *percent = Some(100);
            self.tell_update(cx);
        }
        true
    }

    /// Once what drew the update is gone, the app does again.
    pub(in crate::app) fn sweep_update_drawer(&mut self, cx: &mut Context<Self>) {
        let gone = (self.updating.drawer)
            .take_if(|drawer| self.workspace.slot(drawer).is_none())
            .is_some();
        if gone {
            cx.notify();
        }
    }

    /// What the shell is told of the update now.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn told_update(&self) -> Data {
        self.updating.data()
    }

    /// As if the offer were downloading, `percent` of it in.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn pretend_download(&mut self, percent: u8, cx: &mut Context<Self>) {
        let Some(release) = self.updating.offer.take() else {
            return;
        };
        self.updating.step = Step::Installing {
            label: "Downloading".into(),
            percent: Some(percent),
            release,
            going: Arc::new(AtomicBool::new(true)),
        };
        self.tell_update(cx);
    }

    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn end_download(&mut self, cx: &mut Context<Self>) {
        self.updating.step = Step::No;
        self.tell_update(cx);
    }

    /// Shares how the update stands with this window's views.
    pub(super) fn tell_update(&mut self, cx: &mut Context<Self>) {
        let data = self.updating.data();
        // What it opened on the offer is not to open again on the next one.
        if data == Data::Nil
            && let Some(drawer) = &self.updating.drawer
        {
            self.workspace
                .send("app:update", drawer, Data::from("ended"));
        }
        self.published("update", data, cx);
    }
}

impl Updating {
    /// `app.update`: nil with nothing to offer.
    fn data(&self) -> Data {
        let (step, release, percent) = match (&self.step, &self.offer) {
            (
                Step::Installing {
                    percent, release, ..
                },
                _,
            ) if *percent == Some(100) => ("installing", release, None),
            (
                Step::Installing {
                    percent, release, ..
                },
                _,
            ) => ("downloading", release, *percent),
            (_, Some(release)) => ("offered", release, None),
            _ => return Data::Nil,
        };
        let source = crate::update::source();
        let mut fields = vec![
            ("step", Data::from(step)),
            ("version", Data::from(release.version.as_str())),
            ("page", Data::from(release.page.as_str())),
            (
                "installs",
                Data::Bool(source.is_some_and(|source| release.installable(source))),
            ),
            (
                "notes",
                Data::List(
                    release
                        .notes
                        .iter()
                        .map(|note| Data::from(note.as_str()))
                        .collect(),
                ),
            ),
        ];
        if let Some(source) = source {
            fields.push(("current", Data::from(source.version.as_str())));
        }
        if let Some(percent) = percent {
            fields.push(("percent", Data::Integer(percent.into())));
        }
        Data::map(fields)
    }
}
